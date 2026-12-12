//! Safe, explicit local CSV exports for OnlyOffice and Excel (UTF-8 BOM; ';').
use std::{fs, path::Path};
use rusqlite::Connection;
use crate::{catalog::{self, DebtFilter}, history, ledger::Direction, locale};

fn cell(value: &str) -> String {
    // Excel/OnlyOffice can interpret formula-looking text as executable formulas.
    // Escape before CSV encoding. Preserve full text (including quotes/newlines).
    if value.trim_start().chars().next().is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r')) {
        format!("'{value}")
    } else {
        value.to_owned()
    }
}
fn number(cents: i64) -> String {
    locale::euro(cents).trim_end_matches(" €").to_owned()
}
fn csv_bytes(rows: Vec<Vec<String>>) -> Result<Vec<u8>,String> {
    let mut writer=csv::WriterBuilder::new().delimiter(b';')
        .from_writer(Vec::<u8>::new());
    for row in rows {
        writer.write_record(row).map_err(|e|e.to_string())?;
    }
    let raw=writer.into_inner().map_err(|e|e.to_string())?;
    let mut result=vec![0xEF,0xBB,0xBF]; // Excel/OnlyOffice UTF-8 hint.
    result.extend_from_slice(&raw);
    Ok(result)
}
pub fn debts_csv(db: &Connection) -> Result<Vec<u8>,String> {
    let entries=catalog::list_debts(db,&DebtFilter{include_archived:true,..Default::default()})
        .map_err(|e|e.to_string())?;
    let mut rows=vec![vec![
        "Person".into(),"Direction".into(),"Original (EUR)".into(),
        "Opening paid without date (EUR)".into(),"Dated repayments (EUR)".into(),
        "Remaining (EUR)".into(),"Opening date".into(),"Date known".into(),
        "Description".into(),"Status".into(),
    ]];
    for debt in entries {
        let dated=debt.paid_cents - debt.legacy_paid_cents;
        rows.push(vec![
            cell(&debt.person_name),
            (if debt.direction==Direction::IOwe{"I owe"}else{"Owed to me"}).into(),
            number(debt.principal_cents),number(debt.legacy_paid_cents),
            number(dated),number(debt.remaining_cents),
            if debt.opened_on_known { locale::german_date(&debt.opened_on) } else { String::new() },
            (if debt.opened_on_known{"Yes"}else{"No"}).into(),
            cell(&debt.description),
            (if debt.archived{"Archived"}else if debt.remaining_cents==0{"Settled"}else{"Open"}).into(),
        ]);
    }
    csv_bytes(rows)
}
pub fn payments_csv(db: &Connection) -> Result<Vec<u8>,String> {
    let payments=history::list_payments(db,None,true).map_err(|e|e.to_string())?;
    let mut rows=vec![vec![
        "Date".into(),"Person".into(),"Direction".into(),"Amount (EUR)".into(),
        "Method".into(),"Notes".into(),"Status".into(),
        "Reversal reason".into(),"Replaces payment ID".into(),
    ]];
    for payment in payments {
        rows.push(vec![
            locale::german_date(&payment.paid_on),
            cell(&payment.person_name),
            (if payment.direction==Direction::IOwe{"I repaid"}else{"I received"}).into(),
            number(payment.amount_cents),
            format!("{:?}",payment.method),
            cell(&payment.notes),
            (if payment.reversed_at.is_some(){"Reversed"}else{"Active"}).into(),
            cell(&payment.reversal_reason),
            payment.replaces_payment_id.map(|x|x.to_string()).unwrap_or_default(),
        ]);
    }
    csv_bytes(rows)
}
pub fn save(path: &Path, contents: &[u8]) -> Result<(),String> {
    if path.extension().and_then(|s|s.to_str()).map(|e|e.eq_ignore_ascii_case("csv"))!=Some(true){
        return Err("Choose a filename ending in .csv".into());
    }
    fs::write(path,contents).map_err(|e|format!("Could not export CSV: {e}"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dangerous_spreadsheet_text_is_escaped() {
        assert_eq!(cell("=HYPERLINK(\"bad\")"),"'=HYPERLINK(\"bad\")");
        assert_eq!(cell(" +2+3"),"' +2+3");
        assert_eq!(cell("Ordinary name"),"Ordinary name");
    }
    #[test]
    fn empty_export_has_headers_and_utf8_bom() {
        let dir=tempfile::tempdir().unwrap();
        let db=crate::storage::open(&dir.path().join("export.sqlite3")).unwrap();
        let bytes=debts_csv(&db).unwrap();
        assert!(bytes.starts_with(&[0xEF,0xBB,0xBF]));
        assert!(String::from_utf8_lossy(&bytes).contains("Opening paid without date"));
    }
}
