use rusqlite::{params, Connection, OptionalExtension, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction { IOwe, OwedToMe }
impl Direction {
    pub(crate) fn as_str(self) -> &'static str { match self { Self::IOwe => "i_owe", Self::OwedToMe => "owed_to_me" } }
    pub(crate) fn from_db(value: &str) -> Result<Self> {
        match value { "i_owe" => Ok(Self::IOwe), "owed_to_me" => Ok(Self::OwedToMe), _ => Err(rusqlite::Error::InvalidQuery) }
    }
}
#[derive(Debug, Clone, Copy)]
pub enum Method { Sparkasse, Revolut, Cash, Other }
impl Method {
    fn as_str(self) -> &'static str { match self { Self::Sparkasse => "sparkasse", Self::Revolut => "revolut", Self::Cash => "cash", Self::Other => "other" } }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Balance { pub principal_cents: i64, pub paid_cents: i64, pub remaining_cents: i64 }

fn invalid() -> rusqlite::Error { rusqlite::Error::InvalidQuery }
pub(crate) fn check_date(date: &str) -> Result<()> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' ||
        !b.iter().enumerate().all(|(i, ch)| i == 4 || i == 7 || ch.is_ascii_digit()) {
        return Err(invalid());
    }
    let parts: Vec<_> = date.split('-').map(str::parse::<u32>).collect();
    if parts.len() != 3 || parts.iter().any(|x| x.is_err()) { return Err(invalid()); }
    let (year, month, day) = (*parts[0].as_ref().unwrap(), *parts[1].as_ref().unwrap(), *parts[2].as_ref().unwrap());
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month { 1|3|5|7|8|10|12 => 31, 4|6|9|11 => 30, 2 => if leap {29} else {28}, _ => return Err(invalid()) };
    if year == 0 || day == 0 || day > days { return Err(invalid()); }
    Ok(())
}
pub fn create_person(db: &Connection, name: &str) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() { return Err(invalid()); }
    db.execute("INSERT INTO people(name) VALUES (?1)", [name])?;
    Ok(db.last_insert_rowid())
}
pub fn create_debt(db: &Connection, person_id: i64, direction: Direction, principal_cents: i64, opened_on: &str, description: &str) -> Result<i64> {
    if principal_cents <= 0 { return Err(invalid()); }
    check_date(opened_on)?;
    let active: Option<i64> = db.query_row(
        "SELECT id FROM people WHERE id = ?1 AND archived = 0",
        [person_id], |r| r.get(0),
    ).optional()?;
    if active.is_none() { return Err(invalid()); }
    db.execute("INSERT INTO debts(person_id,direction,principal_cents,opened_on,description) VALUES (?1,?2,?3,?4,?5)",
        params![person_id, direction.as_str(), principal_cents, opened_on, description])?;
    Ok(db.last_insert_rowid())
}
pub fn balance(db: &Connection, debt_id: i64) -> Result<Option<Balance>> {
    db.query_row("SELECT principal_cents,paid_cents,remaining_cents FROM debt_balances WHERE id=?1", [debt_id],
        |r| Ok(Balance { principal_cents:r.get(0)?, paid_cents:r.get(1)?, remaining_cents:r.get(2)? })).optional()
}
pub fn record_payment(db: &mut Connection, debt_id: i64, amount_cents: i64, paid_on: &str, method: Method, notes: &str) -> Result<i64> {
    if amount_cents <= 0 { return Err(invalid()); }
    check_date(paid_on)?;
    let tx = db.transaction()?;
    let remaining: i64 = tx.query_row("SELECT remaining_cents FROM debt_balances WHERE id=?1", [debt_id], |r| r.get(0))?;
    if amount_cents > remaining { return Err(invalid()); }
    tx.execute("INSERT INTO payments(debt_id,amount_cents,paid_on,method,notes) VALUES (?1,?2,?3,?4,?5)",
        params![debt_id, amount_cents, paid_on, method.as_str(), notes])?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(id)
}
pub fn reverse_payment(db: &mut Connection, payment_id: i64) -> Result<bool> {
    let tx = db.transaction()?;
    let debt_id: Option<i64> = tx.query_row(
        "SELECT debt_id FROM payments WHERE id = ?1 AND reversed_at IS NULL",
        [payment_id], |r| r.get(0),
    ).optional()?;
    let Some(debt_id) = debt_id else { return Ok(false); };
    tx.execute(
        "UPDATE payments SET reversed_at = CURRENT_TIMESTAMP WHERE id = ?1 AND reversed_at IS NULL",
        [payment_id],
    )?;
    // A reversal can turn a settled archived debt into an outstanding one.
    // Reopen both the debt and its person in the same transaction.
    tx.execute("UPDATE debts SET archived = 0 WHERE id = ?1 AND archived = 1", [debt_id])?;
    tx.execute(
        "UPDATE people SET archived = 0
         WHERE id = (SELECT person_id FROM debts WHERE id = ?1) AND archived = 1",
        [debt_id],
    )?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversing_a_settled_archived_payment_reopens_the_debt_and_person() {
        use crate::catalog::{set_debt_archived, set_person_archived};
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("reopen.sqlite3")).unwrap();
        let person = create_person(&db, "Fictional Example").unwrap();
        let debt = create_debt(&db, person, Direction::IOwe, 1_000, "2026-12-01", "").unwrap();
        let payment = record_payment(&mut db, debt, 1_000, "2026-12-02", Method::Cash, "").unwrap();
        set_debt_archived(&mut db, debt, true).unwrap();
        set_person_archived(&mut db, person, true).unwrap();
        assert!(reverse_payment(&mut db, payment).unwrap());
        assert_eq!(balance(&db, debt).unwrap().unwrap().remaining_cents, 1_000);
        let archived: (i64, i64) = db.query_row(
            "SELECT d.archived, p.archived FROM debts d
             JOIN people p ON p.id = d.person_id WHERE d.id = ?1",
            [debt], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        assert_eq!(archived, (0, 0));
    }

    #[test]
    fn installments_and_reversal() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("test.sqlite3")).unwrap();
        let person = create_person(&db, "Example Person").unwrap();
        let debt = create_debt(&db, person, Direction::IOwe, 100_00, "2026-12-10", "").unwrap();
        let payment = record_payment(&mut db, debt, 30_00, "2026-12-10", Method::Cash, "").unwrap();
        assert_eq!(balance(&db, debt).unwrap().unwrap().remaining_cents, 70_00);
        assert!(record_payment(&mut db, debt, 71_00, "2026-12-10", Method::Cash, "").is_err());
        assert!(reverse_payment(&mut db, payment).unwrap());
        assert!(!reverse_payment(&mut db, payment).unwrap());
        assert_eq!(balance(&db, debt).unwrap().unwrap().remaining_cents, 100_00);
        assert!(create_debt(&db, person, Direction::OwedToMe, 100, "2026-02-30", "").is_err());
    }
}
