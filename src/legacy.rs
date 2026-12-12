//! Reviewed one-time migration from the seven-sheet legacy workbook.
//! Preview only reads data; commit writes atomically after explicit confirmation.
use std::{collections::HashMap, fs, path::Path};
use calamine::{open_workbook_auto, Data, DataType, Range, Reader};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use crate::{ledger::{Direction, Method}, locale};

#[derive(Debug, Clone)]
pub struct OldDebt {
    pub person: String,
    pub direction: Direction,
    pub principal: i64,
    pub opening_paid: i64,
    pub description: String,
    pub location: String,
    previous_column: bool,
    stated_paid: Option<i64>,
    stated_remaining: Option<i64>,
}
#[derive(Debug, Clone)]
pub struct OldPayment {
    pub person: String,
    pub direction: Direction,
    pub amount: i64,
    pub date: String,
    pub method: Method,
    pub notes: String,
}
#[derive(Debug, Clone)]
pub struct Preview {
    pub digest: String,
    pub debts: Vec<OldDebt>,
    pub payments: Vec<OldPayment>,
    pub warnings: Vec<String>,
}
fn key(name: &str) -> String { name.trim().to_lowercase() }
fn heading(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect()
}
fn value(cell: &Data) -> String {
    match cell { Data::Empty => String::new(), _ => cell.to_string().trim().to_owned() }
}
fn at(row: &[Data], index: Option<usize>) -> &Data {
    static EMPTY: Data = Data::Empty;
    index.and_then(|i| row.get(i)).unwrap_or(&EMPTY)
}
fn money(cell: &Data) -> Result<i64, String> {
    match cell {
        Data::Empty => return Ok(0),
        Data::String(s) => {
            let s = s.trim();
            if s.is_empty() || matches!(s, "0" | "0,00" | "0.00" | "-") { return Ok(0); }
            if let Ok(n) = locale::euro_cents(s) { return Ok(n); }
            if !s.contains(',') {
                if let Some((a,b)) = s.split_once('.') {
                    if !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit())
                        && (1..=2).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_digit()) {
                        return locale::euro_cents(&format!("{a},{b}")).map_err(str::to_owned);
                    }
                }
            }
            return Err(format!("Unrecognized money: {s}"));
        }
        _ => {}
    }
    let n = cell.as_f64().ok_or("Cell is not a monetary value")?;
    let cents = n * 100.0;
    if !cents.is_finite() || cents < 0.0 || cents > i64::MAX as f64
        || (cents - cents.round()).abs() > 0.0001 {
        return Err("Amount must be nonnegative and have at most 2 decimal places".into());
    }
    Ok(cents.round() as i64)
}
fn date(cell: &Data) -> Result<String, String> {
    if let Some(d) = cell.as_date() { return Ok(d.format("%Y-%m-%d").to_string()); }
    let raw = value(cell);
    if raw.contains('.') { return locale::iso_date(&raw).map_err(str::to_owned); }
    crate::ledger::check_date(&raw).map_err(|_| format!("Invalid date: {raw}"))?;
    Ok(raw)
}
fn method(cell: &Data, notes: String) -> (Method, String) {
    let source = value(cell);
    let parsed = match key(&source).as_str() {
        "sparkasse" | "bank" | "überweisung" => Method::Sparkasse,
        "revolut" => Method::Revolut,
        "cash" | "bar" | "bargeld" => Method::Cash,
        _ => Method::Other,
    };
    if parsed == Method::Other && !source.is_empty() {
        let detail = format!("Source method: {source}");
        (parsed, if notes.is_empty() { detail } else { format!("{notes} | {detail}") })
    } else { (parsed, notes) }
}
fn headers(range: &Range<Data>, required: &[&str]) -> Result<(usize,HashMap<String,usize>),String> {
    for (i,row) in range.rows().enumerate() {
        let named: Vec<_> = row.iter().map(|c| heading(&value(c))).collect();
        if required.iter().all(|n| named.iter().any(|c| c.as_str() == *n)) {
            return Ok((i,named.into_iter().enumerate().map(|(index,name)| (name,index)).collect()));
        }
    }
    Err(format!("Missing required headings: {}", required.join(", ")))
}
fn col(m: &HashMap<String,usize>, names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| m.get(*n).copied())
}
fn read_debts(range: &Range<Data>, sheet: &str, dir: Direction) -> Result<Vec<OldDebt>,String> {
    let (heading,cols)=headers(range,&["PERSON"])?;
    let namecol=col(&cols,&["PERSON"]).ok_or("Missing person")?;
    let principal=col(&cols,&["ORIGINALDEBT","ORIGINALAMOUNT"]).ok_or("Missing original amount")?;
    let previous=col(&cols,&["PREVIOUSLYPAID"]);
    let total=col(&cols,&["TOTALPAID","RETURNED"]);
    let remain=col(&cols,&["REMAINING","STILLOWED"]);
    let note=col(&cols,&["NOTES"]);
    let scheduled=col(&cols,&["NEXTPAYMENT","DUEDATE"]);
    let mut list=Vec::new();
    for (i,row) in range.rows().enumerate().skip(heading+1) {
        let person=value(at(row,Some(namecol)));
        let location=format!("{sheet}, row {}",i+1);
        if person.is_empty() {
            let orphan=money(at(row,Some(principal)))
                .map_err(|e|format!("{location}: invalid unnamed amount: {e}"))?;
            if orphan!=0 {
                return Err(format!("{location}: amount without person"));
            }
            continue;
        }
        let principal=money(at(row,Some(principal))).map_err(|e|format!("{location}: {e}"))?;
        if principal<=0 { return Err(format!("{location}: debt must be positive")); }
        let opening_paid=money(at(row,previous)).map_err(|e|format!("{location}: {e}"))?;
        let stated_paid=total.map(|i|money(at(row,Some(i)))).transpose()
            .map_err(|e|format!("{location}: {e}"))?;
        let stated_remaining=remain.map(|i|money(at(row,Some(i)))).transpose()
            .map_err(|e|format!("{location}: {e}"))?;
        let mut description=value(at(row,note));
        let planned=at(row,scheduled);
        if !matches!(planned,Data::Empty) && !value(planned).is_empty() {
            let item=date(planned).map(|d|locale::german_date(&d))
                .unwrap_or_else(|_|value(planned));
            if !description.is_empty() { description.push_str(" | "); }
            description.push_str(&format!("Legacy due/next payment: {item}"));
        }
        list.push(OldDebt{
            person,direction:dir,principal,opening_paid,
            description,location,
            previous_column:previous.is_some(),stated_paid,stated_remaining,
        });
    }
    Ok(list)
}
fn read_payments(range: &Range<Data>, sheet: &str, dir: Direction) -> Result<Vec<OldPayment>,String> {
    let (heading,cols)=headers(range,&["DATE","PERSON"])?;
    let datecol=col(&cols,&["DATE"]).unwrap();
    let namecol=col(&cols,&["PERSON"]).unwrap();
    let amountcol=col(&cols,&["AMOUNT"]).ok_or("Missing payment amount heading")?;
    let methodcol=col(&cols,&["METHOD"]);
    let notecol=col(&cols,&["NOTES"]);
    let mut list=Vec::new();
    for (i,row) in range.rows().enumerate().skip(heading+1) {
        let person=value(at(row,Some(namecol)));
        let amountcell=at(row,Some(amountcol));
        let datecell=at(row,Some(datecol));
        if person.is_empty() && matches!(amountcell,Data::Empty)
            && matches!(datecell,Data::Empty) { continue; }
        let loc=format!("{sheet}, row {}",i+1);
        if person.is_empty() { return Err(format!("{loc}: payment without person")); }
        let amount=money(amountcell).map_err(|e|format!("{loc}: {e}"))?;
        if amount<=0 { return Err(format!("{loc}: payment must be positive")); }
        let date=date(datecell).map_err(|e|format!("{loc}: {e}"))?;
        let (method,notes)=method(at(row,methodcol),value(at(row,notecol)));
        list.push(OldPayment{person,direction:dir,amount,date,method,notes});
    }
    Ok(list)
}
fn reconcile(result: &mut Preview) {
    let mut counts:HashMap<(String,&'static str),usize>=HashMap::new();
    let mut payments:HashMap<(String,&'static str),i64>=HashMap::new();
    for debt in &result.debts {
        *counts.entry((key(&debt.person),debt.direction.as_str())).or_default()+=1;
    }
    for p in &result.payments {
        let entry=payments.entry((key(&p.person),p.direction.as_str())).or_default();
        match entry.checked_add(p.amount) {
            Some(n)=>*entry=n,
            None=>result.warnings.push("Payment total overflow".into()),
        }
    }
    for ((name,dir),_) in &payments {
        match counts.get(&(name.clone(),*dir)).copied().unwrap_or(0) {
            1=>{},
            0=>result.warnings.push(format!("No debt matches payment for {name}")),
            _=>result.warnings.push(format!("Multiple debts for {name}; cannot assign dated payments")),
        }
    }
    for debt in &mut result.debts {
        let dated=payments.get(&(key(&debt.person),debt.direction.as_str())).copied().unwrap_or(0);
        if !debt.previous_column {
            debt.opening_paid=match debt.stated_paid.and_then(|n|n.checked_sub(dated)) {
                Some(base)=>base,
                None=>{result.warnings.push(format!("{}: returned amount is less than dated payments",debt.location));continue;},
            };
        }
        let Some(paid)=debt.opening_paid.checked_add(dated) else {
            result.warnings.push(format!("{}: amount overflow",debt.location));continue;
        };
        if paid>debt.principal {
            result.warnings.push(format!("{}: total payments exceed principal",debt.location));
        }
        if debt.stated_paid.is_some_and(|n|n!=paid) {
            result.warnings.push(format!("{}: total paid does not match opening plus dated payments",debt.location));
        }
        if debt.stated_remaining.is_some_and(|n|debt.principal.checked_sub(paid)!=Some(n)) {
            result.warnings.push(format!("{}: remaining balance does not reconcile",debt.location));
        }
    }
}
/// Read locally for preview, without changing any financial records.
pub fn preview(path: &Path) -> Result<Preview,String> {
    let bytes=fs::read(path).map_err(|e|format!("Cannot read workbook: {e}"))?;
    if bytes.len()>25*1024*1024 {return Err("Workbook larger than 25 MB".into());}
    let digest=format!("{:x}",Sha256::digest(&bytes));
    let mut book=open_workbook_auto(path).map_err(|e|format!("Cannot open workbook: {e}"))?;
    for name in ["Debts","Payments","Owed to Me","Money Returned"] {
        if !book.sheet_names().iter().any(|s|s==name) {
            return Err(format!("Required worksheet '{name}' is missing"));
        }
    }
    let mut debts=read_debts(&book.worksheet_range("Debts").map_err(|e|e.to_string())?,
        "Debts",Direction::IOwe)?;
    debts.extend(read_debts(&book.worksheet_range("Owed to Me").map_err(|e|e.to_string())?,
        "Owed to Me",Direction::OwedToMe)?);
    let mut payments=read_payments(&book.worksheet_range("Payments").map_err(|e|e.to_string())?,
        "Payments",Direction::IOwe)?;
    payments.extend(read_payments(&book.worksheet_range("Money Returned").map_err(|e|e.to_string())?,
        "Money Returned",Direction::OwedToMe)?);
    let mut result=Preview{digest,debts,payments,warnings:Vec::new()};
    if result.debts.is_empty(){result.warnings.push("Workbook has no debt rows".into());}
    reconcile(&mut result);
    Ok(result)
}
/// Must be called after visible review/confirmation. No partial imports.
pub fn commit(db:&mut Connection,source:&Preview)->Result<(usize,usize),String> {
    if source.debts.is_empty() || !source.warnings.is_empty(){
        return Err("Fix all import warnings before confirmation".into());
    }
    let tx=db.transaction().map_err(|e|e.to_string())?;
    if tx.query_row("SELECT id FROM legacy_workbook_import WHERE id=1",[],|r|r.get::<_,i64>(0))
        .optional().map_err(|e|e.to_string())?.is_some(){
        return Err("A legacy workbook was already imported. Reimport would duplicate debts".into());
    }
    // Defensive check even for previews constructed outside the normal UI flow.
    // The historical workbook identifies repayments by person, not debt ID.
    // Never guess which of several same-person debts a payment belongs to.
    for payment in &source.payments {
        let matches=source.debts.iter().filter(|debt|
            key(&debt.person)==key(&payment.person) &&
            debt.direction==payment.direction
        ).count();
        if matches!=1 {
            return Err(format!("Payment for {} has {} matching debts; import is ambiguous",
                payment.person,matches));
        }
    }
    let mut people:HashMap<String,i64>=HashMap::new();
    let mut debts:HashMap<(String,&'static str),i64>=HashMap::new();
    for debt in &source.debts {
        let name=key(&debt.person);
        let id=if let Some(id)=people.get(&name){*id}else{
            let found:Vec<i64>={
                let mut stmt=tx.prepare("SELECT id FROM people WHERE lower(trim(name))=lower(trim(?1))")
                    .map_err(|e|e.to_string())?;
                let rows=stmt.query_map([&debt.person],|r|r.get(0)).map_err(|e|e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<i64>>>().map_err(|e|e.to_string())?
            };
            if found.len()>1{return Err(format!("More than one existing person named {}",debt.person));}
            let id=if let Some(id)=found.first(){
                tx.execute("UPDATE people SET archived=0 WHERE id=?1",[id])
                    .map_err(|e|e.to_string())?;
                *id
            } else {
                tx.execute("INSERT INTO people(name) VALUES (?1)",[&debt.person])
                    .map_err(|e|e.to_string())?;
                tx.last_insert_rowid()
            };
            people.insert(name.clone(),id);
            id
        };
        tx.execute(
            "INSERT INTO debts(person_id,direction,principal_cents,opened_on,opened_on_known,
                               description,legacy_paid_cents)
             VALUES (?1,?2,?3,'1970-01-01',0,?4,?5)",
            params![id,debt.direction.as_str(),debt.principal,&debt.description,debt.opening_paid],
        ).map_err(|e|e.to_string())?;
        debts.insert((name,debt.direction.as_str()),tx.last_insert_rowid());
    }
    for payment in &source.payments {
        let debt_id=*debts.get(&(key(&payment.person),payment.direction.as_str()))
            .ok_or_else(||format!("Unmatched payment: {}",payment.person))?;
        let remaining:i64=tx.query_row("SELECT remaining_cents FROM debt_balances WHERE id=?1",
            [debt_id],|r|r.get(0)).map_err(|e|e.to_string())?;
        if payment.amount>remaining {
            return Err(format!("Payment for {} exceeds the balance",payment.person));
        }
        tx.execute(
            "INSERT INTO payments(debt_id,amount_cents,paid_on,method,notes)
             VALUES (?1,?2,?3,?4,?5)",
            params![debt_id,payment.amount,&payment.date,payment.method.as_str(),&payment.notes],
        ).map_err(|e|e.to_string())?;
    }
    tx.execute(
        "INSERT INTO legacy_workbook_import(id,sha256,debt_rows,payment_rows)
         VALUES (1,?1,?2,?3)",
        params![&source.digest,source.debts.len() as i64,source.payments.len() as i64],
    ).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())?;
    Ok((source.debts.len(),source.payments.len()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_paid_is_not_a_fabricated_payment() {
        let mut p=Preview{digest:"fictional".into(),debts:vec![OldDebt{
            person:"Test Person".into(),direction:Direction::IOwe,principal:10000,
            opening_paid:2000,description:String::new(),location:"fixture".into(),
            previous_column:true,stated_paid:Some(3000),stated_remaining:Some(7000),
        }],payments:vec![OldPayment{
            person:"Test Person".into(),direction:Direction::IOwe,amount:1000,
            date:"2026-03-01".into(),method:Method::Cash,notes:String::new(),
        }],warnings:vec![]};
        reconcile(&mut p);
        assert!(p.warnings.is_empty());
        let dir=tempfile::tempdir().unwrap();
        let mut db=crate::storage::open(&dir.path().join("test.sqlite3")).unwrap();
        commit(&mut db,&p).unwrap();
        let rows=crate::catalog::list_debts(&db,&Default::default()).unwrap();
        assert_eq!(rows[0].paid_cents,3000);
        assert_eq!(rows[0].remaining_cents,7000);
        assert!(commit(&mut db,&p).is_err());
    }
    #[test]
    fn amounts_remain_exact() {
        assert_eq!(money(&Data::Float(12.50)).unwrap(),1250);
        assert_eq!(money(&Data::String("1.234,56".into())).unwrap(),123456);
        assert!(money(&Data::Float(-1.0)).is_err());
    }
}
