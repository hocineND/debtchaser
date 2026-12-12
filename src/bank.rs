//! Offline Sparkasse CSV-CAMT import. Preview does not modify SQLite.
//!
//! Safety: every payment needs an explicitly selected debt plus a final confirm.
//! Bank data is parsed in memory; only SHA-256 fingerprints of accepted records
//! are retained (in imported_bank_payments), never full statements or IBANs.
use std::{collections::{HashMap, HashSet}, fs, path::Path};
use csv::{ReaderBuilder, StringRecord, Trim};
use encoding_rs::WINDOWS_1252;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use crate::{catalog::{self, DebtFilter, DebtRow}, ledger::{self, Direction}, locale};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_TRANSACTIONS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duplicate {
    No,
    AlreadyImported,
    RepeatedInFile,
}
#[derive(Debug, Clone)]
pub struct BankRow {
    pub index: usize,
    pub fingerprint: String,
    pub booking_date: String,
    pub value_date: Option<String>,
    pub counterparty: String,
    pub purpose: String,
    pub booking_type: String,
    pub signed_cents: i64,
    pub booked: bool,
    pub duplicate: Duplicate,
    /// Informational only: never auto-selected or committed.
    pub suggested_debt: Option<i64>,
}
impl BankRow {
    pub fn direction(&self) -> Direction {
        if self.signed_cents < 0 { Direction::IOwe } else { Direction::OwedToMe }
    }
    pub fn amount_cents(&self) -> i64 { self.signed_cents.abs() }
    pub fn selectable(&self) -> bool {
        self.booked && self.duplicate == Duplicate::No
    }
}
#[derive(Debug, Clone)]
pub struct Preview {
    pub filename: String,
    pub rows: Vec<BankRow>,
    pub skipped_blank: usize,
    pub warnings: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval {
    pub index: usize,
    pub debt_id: i64,
    /// Only true after a *separate* explicit override of a matching manual
    /// payment (same debt, amount and booking date). The default is false.
    pub allow_manual_match: bool,
    /// Reconfirm when the selected debt has undated legacy opening payments.
    /// The bank transfer may already be included in those opening totals.
    pub allow_legacy_overlap: bool,
}

fn simple(s: &str) -> String {
    s.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}
fn field_key(s: &str) -> String {
    s.trim().trim_start_matches('\u{feff}').to_lowercase()
        .replace('ä', "ae").replace('ö', "oe")
        .replace('ü', "ue").replace('ß', "ss")
        .chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}
fn fields(record: &StringRecord) -> Vec<String> {
    record.iter().map(field_key).collect()
}
fn find(headers: &[String], choices: &[&str]) -> Option<usize> {
    choices.iter().find_map(|candidate| headers.iter().position(|h| h == candidate))
}
fn get<'a>(record: &'a StringRecord, index: Option<usize>) -> &'a str {
    index.and_then(|i| record.get(i)).unwrap_or("").trim()
}
fn booking_date(raw: &str) -> Result<String, String> {
    let date = raw.trim();
    if date.contains('.') { return locale::iso_date(date).map_err(str::to_owned); }
    ledger::check_date(date).map_err(|_|format!("Invalid booking date: {date}"))?;
    Ok(date.to_owned())
}
/// Strict German signed EUR parsing, always integer cents.
fn amount(raw: &str) -> Result<i64,String> {
    let text=raw.trim().trim_end_matches("EUR").trim().trim_end_matches('€').trim();
    let (negative,digits)=if let Some(v)=text.strip_prefix('-') {
        (true,v.trim())
    } else if let Some(v)=text.strip_prefix('+') {
        (false,v.trim())
    } else { (false,text) };
    let cents=if digits=="0" || digits=="0,00" { 0 }
        else { locale::euro_cents(digits).map_err(str::to_owned)? };
    if negative { cents.checked_neg().ok_or("Amount overflow".into()) } else { Ok(cents) }
}
fn digest(parts: &[&str]) -> String {
    let mut h=Sha256::new();
    for part in parts {
        // Length-delimited fields prevent concat ambiguities.
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    format!("{:x}",h.finalize())
}
fn suggested_id(name: &str, direction: Direction, amount: i64, debts: &[DebtRow]) -> Option<i64> {
    let target=simple(name);
    if target.len()<3 { return None; }
    let candidates:Vec<_>=debts.iter()
        .filter(|debt| debt.direction==direction && debt.remaining_cents>=amount
            && simple(&debt.person_name)==target)
        .map(|debt|debt.id)
        .collect();
    if candidates.len()==1 { candidates.first().copied() } else { None }
}
fn manual_match(
    db: &Connection,
    debt_id: i64,
    date: &str,
    amount_cents: i64,
) -> Result<bool,String> {
    let count:i64=db.query_row(
        "SELECT count(*) FROM payments
         WHERE debt_id=?1 AND paid_on=?2 AND amount_cents=?3 AND reversed_at IS NULL",
        params![debt_id,date,amount_cents],|r|r.get(0),
    ).map_err(|e|e.to_string())?;
    Ok(count>0)
}
pub fn possible_manual_match(db: &Connection, row: &BankRow, debt_id: i64) -> Result<bool,String> {
    manual_match(db,debt_id,&row.booking_date,row.amount_cents())
}
fn decode(bytes: &[u8]) -> Result<String,String> {
    if bytes.starts_with(&[0xEF,0xBB,0xBF]) {
        return String::from_utf8(bytes[3..].to_vec()).map_err(|_|"Invalid UTF-8 data".into());
    }
    if let Ok(s)=std::str::from_utf8(bytes) { return Ok(s.to_owned()); }
    let (decoded,_,errors)=WINDOWS_1252.decode(bytes);
    if errors { return Err("File encoding could not be decoded".into()); }
    Ok(decoded.into_owned())
}

pub fn preview(db: &Connection, path: &Path) -> Result<Preview,String> {
    let bytes=fs::read(path).map_err(|e|format!("Cannot read bank CSV: {e}"))?;
    if bytes.is_empty() || bytes.len()>MAX_BYTES {
        return Err("Bank CSV must be nonempty and smaller than 8 MB".into());
    }
    preview_bytes(db,&bytes,
        path.file_name().and_then(|n|n.to_str()).unwrap_or("Sparkasse CSV"))
}

/// Same parser with synthetic inputs for tests (never commit real bank data).
fn preview_bytes(db: &Connection, bytes: &[u8], filename: &str) -> Result<Preview,String> {
    let text=decode(bytes)?;
    let mut reader=ReaderBuilder::new().delimiter(b';').has_headers(false)
        .trim(Trim::All).flexible(true).from_reader(text.as_bytes());
    let mut records=reader.records();
    let mut header_row: Option<Vec<String>>=None;
    let mut skipped=0usize;
    for _ in 0..15 {
        let next=records.next().ok_or("No recognizable Sparkasse CSV-CAMT header")?;
        let record=next.map_err(|e|format!("Bad CSV header: {e}"))?;
        let names=fields(&record);
        let date=find(&names,&["buchungstag","buchungsdatum","buchung","bookingdate"]);
        let money=find(&names,&["betrag","betrageur","umsatzeur","betragindeur"]);
        let debit=find(&names,&["solleur","soll"]);
        let credit=find(&names,&["habeneur","haben"]);
        if date.is_some() && (money.is_some() || debit.is_some() && credit.is_some()) {
            header_row=Some(names);
            break;
        }
        skipped+=1;
    }
    let headers=header_row.ok_or("Not a recognized Sparkasse CSV-CAMT export (required booking date and EUR amount headings)")?;
    let date_idx=find(&headers,&["buchungstag","buchungsdatum","buchung","bookingdate"])
        .ok_or("Booking date column missing")?;
    let amount_idx=find(&headers,&["betrag","betrageur","umsatzeur","betragindeur"]);
    let debit_idx=find(&headers,&["solleur","soll"]);
    let credit_idx=find(&headers,&["habeneur","haben"]);
    let value_idx=find(&headers,&["valutadatum","wertstellung","wertstellungsdatum","valuta"]);
    let account_idx=find(&headers,&["auftragskonto","kontonummer","konto","kontoiban"]);
    let name_idx=find(&headers,&[
        "beguenstigterzahlungspflichtiger","auftraggeberbeguenstigter",
        "beguenstigterauftraggeber","empfaengerauftraggebername",
        "namezahlungsbeteiligter","namezahlungsverkehrspartner",
    ]);
    let purpose_idx=find(&headers,&["verwendungszweck","umsatzinformation","vwz","buchungsdetails"]);
    let iban_idx=find(&headers,&["kontonummeriban","empfaengerauftraggeberiban","iban","ibanbeguenstigter"]);
    let kind_idx=find(&headers,&["buchungstext","umsatzart","buchungsart","buchungsschluessel"]);
    let info_idx=find(&headers,&["info","status"]);
    let ref_idx=find(&headers,&["kundenreferenz","referenznummer","endtoendidentifikation","endtoendid","ereference"]);
    let currency_idx=find(&headers,&["waehrung","currency","waehrungscode"]);
    let amount_marks_eur=amount_idx.and_then(|i|headers.get(i))
        .is_some_and(|h|h.contains("eur")) ||
        debit_idx.and_then(|i|headers.get(i)).is_some_and(|h|h.contains("eur")) &&
        credit_idx.and_then(|i|headers.get(i)).is_some_and(|h|h.contains("eur"));
    if currency_idx.is_none() && !amount_marks_eur {
        return Err("Sparkasse CSV does not explicitly identify EUR amounts or a currency column".into());
    }
    let debts=catalog::list_debts(db,&DebtFilter::default()).map_err(|e|e.to_string())?;
    let mut result=Preview{
        filename:filename.to_owned(),rows:Vec::new(),skipped_blank:0,warnings:Vec::new(),
    };
    if name_idx.is_none(){
        result.warnings.push("Counterparty-name column was not found. No debt suggestions will be made.".into());
    }
    let mut seen:HashSet<String>=HashSet::new();
    for (index,entry) in records.enumerate() {
        if index>=MAX_TRANSACTIONS {
            return Err("Too many transactions in one CSV (maximum 10,000)".into());
        }
        let record=entry.map_err(|e|format!("CSV row {}: {e}",index+skipped+2))?;
        let date_text=get(&record,Some(date_idx));
        let money_text= if let Some(i)=amount_idx {
            get(&record,Some(i))
        }else{""};
        if record.iter().all(|v|v.trim().is_empty()){
            result.skipped_blank+=1;continue;
        }
        if date_text.is_empty() && money_text.is_empty() && debit_idx
            .is_none_or(|i|get(&record,Some(i)).is_empty())
            && credit_idx.is_none_or(|i|get(&record,Some(i)).is_empty()) {
            result.skipped_blank+=1;continue;
        }
        let rownum=index+skipped+2;
        let booking=booking_date(date_text).map_err(|e|format!("CSV row {rownum}: {e}"))?;
        let signed=if amount_idx.is_some(){
            amount(money_text).map_err(|e|format!("CSV row {rownum}: {e}"))?
        }else{
            let debit=amount(get(&record,debit_idx))
                .map_err(|e|format!("CSV row {rownum}, debit: {e}"))?;
            let credit=amount(get(&record,credit_idx))
                .map_err(|e|format!("CSV row {rownum}, credit: {e}"))?;
            if debit<0 || credit<0 || (debit>0 && credit>0) {
                return Err(format!("CSV row {rownum}: invalid debit/credit amounts"));
            }
            credit.checked_sub(debit).ok_or("Bank amount overflow")?
        };
        if signed==0{
            result.skipped_blank+=1;
            continue;
        }
        let currency=get(&record,currency_idx);
        let mut booked=true;
        if !currency.is_empty() && !currency.eq_ignore_ascii_case("EUR") {
            booked=false;
            result.warnings.push(format!("CSV row {rownum}: foreign currency {currency}; import disabled"));
        }
        let status=get(&record,info_idx);
        if !status.is_empty() && !field_key(status).contains("gebucht") {
            booked=false;
            result.warnings.push(format!("CSV row {rownum}: booking status not confirmed; import disabled"));
        }
        let value_date=if get(&record,value_idx).is_empty(){None}else{
            Some(booking_date(get(&record,value_idx))
                .map_err(|e|format!("CSV row {rownum}, value date: {e}"))?)
        };
        let counterparty=get(&record,name_idx).to_owned();
        let kind=get(&record,kind_idx).to_owned();
        let mut purpose=get(&record,purpose_idx).to_owned();
        // Some CSV-CAMT variants split Verwendungszweck over Vwz.1 ... Vwz.14.
        if purpose.is_empty(){
            for field in 1..=14 {
                let key=format!("vwz{field}");
                if let Some(i)=find(&headers,&[&key]) {
                    let part=get(&record,Some(i));
                    if !part.is_empty(){
                        if !purpose.is_empty(){purpose.push(' ');}
                        purpose.push_str(part);
                    }
                }
            }
        }
        let iban=get(&record,iban_idx);
        let reference=get(&record,ref_idx);
        let account=get(&record,account_idx);
        let fingerprint=digest(&[
            &simple(account), &booking, value_date.as_deref().unwrap_or(""),
            &signed.to_string(), &simple(&counterparty),
            &simple(iban), &simple(reference), &simple(&purpose), &simple(&kind),
        ]);
        let prior:bool=db.query_row(
            "SELECT EXISTS(SELECT 1 FROM imported_bank_payments WHERE fingerprint=?1)",
            [&fingerprint],|r|r.get(0),
        ).map_err(|e|e.to_string())?;
        let duplicate=if !seen.insert(fingerprint.clone()){
            Duplicate::RepeatedInFile
        }else if prior {
            Duplicate::AlreadyImported
        }else{Duplicate::No};
        let direction=if signed<0{Direction::IOwe}else{Direction::OwedToMe};
        let row=BankRow{
            index, fingerprint,booking_date:booking,value_date,counterparty,purpose,
            booking_type:kind,signed_cents:signed,booked,duplicate,
            suggested_debt:suggested_id(get(&record,name_idx),direction,
                signed.checked_abs().ok_or("Bank amount overflow")?,&debts),
        };
        result.rows.push(row);
    }
    if result.rows.is_empty(){
        result.warnings.push("No signed, dated financial transactions in the selected file.".into());
    }
    Ok(result)
}

/// Executes only explicit per-row approvals. Every validation happens again
/// inside one transaction, so changing balances/duplicates cannot slip through.
pub fn commit(db: &mut Connection, preview: &Preview, approvals: &[Approval])
    -> Result<usize,String> {
    if approvals.is_empty(){return Err("Choose at least one payment to import".into());}
    let mut unique=HashSet::new();
    for approval in approvals {
        if !unique.insert(approval.index) {
            return Err("A bank row was selected more than once".into());
        }
    }
    let tx=db.transaction().map_err(|e|e.to_string())?;
    for approval in approvals {
        let row=preview.rows.iter().find(|row|row.index==approval.index)
            .ok_or("Bank transaction no longer exists in preview")?;
        if !row.selectable(){
            return Err(format!("Bank row {} cannot be imported (duplicate or unbooked)",row.index+1));
        }
        let already:bool=tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM imported_bank_payments WHERE fingerprint=?1)",
            [&row.fingerprint],|r|r.get(0),
        ).map_err(|e|e.to_string())?;
        if already {return Err(format!("Bank row {} was already imported",row.index+1));}
        let state:Option<(String,i64,i64,i64)>=tx.query_row(
            "SELECT d.direction,b.remaining_cents,d.archived+p.archived,d.legacy_paid_cents
             FROM debts d JOIN debt_balances b ON d.id=b.id
             JOIN people p ON p.id=d.person_id WHERE d.id=?1",
            [approval.debt_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).optional().map_err(|e|e.to_string())?;
        let (direction,remaining,archived,legacy_paid)=state.ok_or("Selected debt no longer exists")?;
        if legacy_paid>0 && !approval.allow_legacy_overlap {
            return Err(format!("Bank row {} may overlap an undated opening balance; separate acknowledgement required",row.index+1));
        }
        if direction!=row.direction().as_str() || archived>0 || remaining<row.amount_cents(){
            return Err(format!("Bank row {} doesn't match an active debt with sufficient balance",row.index+1));
        }
        let matched:i64=tx.query_row(
            "SELECT count(*) FROM payments
             WHERE debt_id=?1 AND paid_on=?2 AND amount_cents=?3 AND reversed_at IS NULL",
            params![approval.debt_id,&row.booking_date,row.amount_cents()],
            |r|r.get(0),
        ).map_err(|e|e.to_string())?;
        if matched>0 && !approval.allow_manual_match {
            return Err(format!("Bank row {} may duplicate a manually recorded installment; explicit override required",row.index+1));
        }
        let note=if row.purpose.trim().is_empty(){
            format!("Sparkasse CSV-CAMT: {}",row.booking_type)
        }else{
            format!("Sparkasse CSV-CAMT: {}",row.purpose)
        };
        tx.execute(
            "INSERT INTO payments(debt_id,amount_cents,paid_on,method,notes)
             VALUES (?1,?2,?3,'sparkasse',?4)",
            params![approval.debt_id,row.amount_cents(),&row.booking_date,note],
        ).map_err(|e|e.to_string())?;
        let payment_id=tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO imported_bank_payments(fingerprint,payment_id)
             VALUES (?1,?2)",
            params![&row.fingerprint,payment_id],
        ).map_err(|e|e.to_string())?;
    }
    tx.commit().map_err(|e|format!("No payments were imported: {e}"))?;
    Ok(approvals.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{create_person,create_debt,record_payment,Method};
    const FIXTURE:&str=concat!(
        "\"Auftragskonto\";\"Buchungstag\";\"Valutadatum\";\"Buchungstext\";",
        "\"Verwendungszweck\";\"Beguenstigter/Zahlungspflichtiger\";",
        "\"Kontonummer/IBAN\";\"Betrag\";\"Waehrung\";\"Info\"\n",
        "\"DETEST\";\"03.12.2026\";\"03.12.2026\";\"UEBERWEISUNG\";",
        "\"Loan installment\";\"Alice Example\";\"DEDEMO\";\"-25,50\";\"EUR\";\"Umsatz gebucht\"\n",
        "\"DETEST\";\"04.12.2026\";\"04.12.2026\";\"GUTSCHRIFT\";",
        "\"Loan repaid\";\"Bob Example\";\"DEDEMO\";\"50,00\";\"EUR\";\"Umsatz gebucht\"\n",
    );
    #[test]
    fn previews_without_writing_and_commits_only_approved_rows(){
        let dir=tempfile::tempdir().unwrap();
        let mut db=crate::storage::open(&dir.path().join("bank.sqlite3")).unwrap();
        let a=create_person(&db,"Alice Example").unwrap();
        let b=create_person(&db,"Bob Example").unwrap();
        let owe=create_debt(&db,a,Direction::IOwe,10_000,"2026-12-01","").unwrap();
        let receive=create_debt(&db,b,Direction::OwedToMe,10_000,"2026-12-01","").unwrap();
        let p=preview_bytes(&db,FIXTURE.as_bytes(),"fake.csv").unwrap();
        assert_eq!(p.rows.len(),2);
        assert_eq!(p.rows[0].signed_cents,-2_550);
        assert_eq!(p.rows[0].suggested_debt,Some(owe));
        assert_eq!(p.rows[1].suggested_debt,Some(receive));
        let before:i64=db.query_row("SELECT count(*) FROM payments",[],|r|r.get(0)).unwrap();
        assert_eq!(before,0);
        assert!(commit(&mut db,&p,&[]).is_err());
        assert_eq!(commit(&mut db,&p,&[Approval{
            index:0,debt_id:owe,allow_manual_match:false,allow_legacy_overlap:false
        }]).unwrap(),1);
        assert!(commit(&mut db,&p,&[Approval{
            index:0,debt_id:owe,allow_manual_match:false,allow_legacy_overlap:false
        }]).is_err());
        let again=preview_bytes(&db,FIXTURE.as_bytes(),"fake.csv").unwrap();
        assert_eq!(again.rows[0].duplicate,Duplicate::AlreadyImported);
        assert_eq!(again.rows[1].duplicate,Duplicate::No);
    }
    #[test]
    fn candidate_collision_and_manual_duplicate_protection(){
        let dir=tempfile::tempdir().unwrap();
        let mut db=crate::storage::open(&dir.path().join("bank2.sqlite3")).unwrap();
        let a=create_person(&db,"Alice Example").unwrap();
        let debt=create_debt(&db,a,Direction::IOwe,10_000,"2026-12-01","").unwrap();
        record_payment(&mut db,debt,2_550,"2026-12-03",Method::Cash,"").unwrap();
        let p=preview_bytes(&db,FIXTURE.as_bytes(),"fake.csv").unwrap();
        assert!(possible_manual_match(&db,&p.rows[0],debt).unwrap());
        assert!(commit(&mut db,&p,&[Approval{
            index:0,debt_id:debt,allow_manual_match:false,allow_legacy_overlap:false
        }]).is_err());
        assert_eq!(commit(&mut db,&p,&[Approval{
            index:0,debt_id:debt,allow_manual_match:true,allow_legacy_overlap:false
        }]).unwrap(),1);
        assert_eq!(crate::ledger::balance(&db,debt).unwrap().unwrap().remaining_cents,4_900);
    }
    #[test]
    fn rejects_pending_and_wrong_direction_without_partial_commit(){
        let dir=tempfile::tempdir().unwrap();
        let mut db=crate::storage::open(&dir.path().join("bank3.sqlite3")).unwrap();
        let a=create_person(&db,"Alice Example").unwrap();
        let owe=create_debt(&db,a,Direction::IOwe,10_000,"2026-12-01","").unwrap();
        let p=preview_bytes(&db,FIXTURE.as_bytes(),"fake.csv").unwrap();
        assert!(commit(&mut db,&p,&[
            Approval{index:0,debt_id:owe,allow_manual_match:false,allow_legacy_overlap:false},
            Approval{index:1,debt_id:owe,allow_manual_match:false,allow_legacy_overlap:false},
        ]).is_err());
        let n:i64=db.query_row("SELECT count(*) FROM payments",[],|r|r.get(0)).unwrap();
        assert_eq!(n,0);
        let pending=FIXTURE.replace("Umsatz gebucht","Umsatz vorgemerkt");
        let p=preview_bytes(&db,pending.as_bytes(),"fake.csv").unwrap();
        assert!(!p.rows[0].selectable());
    }
}
