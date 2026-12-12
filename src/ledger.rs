use rusqlite::{params, Connection, OptionalExtension, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction { IOwe, OwedToMe }
impl Direction {
    pub(crate) fn as_str(self) -> &'static str { match self { Self::IOwe => "i_owe", Self::OwedToMe => "owed_to_me" } }
    pub(crate) fn from_db(value: &str) -> Result<Self> {
        match value { "i_owe" => Ok(Self::IOwe), "owed_to_me" => Ok(Self::OwedToMe), _ => Err(rusqlite::Error::InvalidQuery) }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method { Sparkasse, Revolut, Cash, Other }
impl Method {
    pub(crate) fn as_str(self) -> &'static str { match self { Self::Sparkasse => "sparkasse", Self::Revolut => "revolut", Self::Cash => "cash", Self::Other => "other" } }
    pub(crate) fn from_db(value: &str) -> Result<Self> {
        match value {
            "sparkasse" => Ok(Self::Sparkasse),
            "revolut" => Ok(Self::Revolut),
            "cash" => Ok(Self::Cash),
            "other" => Ok(Self::Other),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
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
    let (remaining, debt_archived, person_archived): (i64, i64, i64) = tx.query_row(
        "SELECT b.remaining_cents, d.archived, p.archived
         FROM debt_balances b
         JOIN debts d ON d.id = b.id
         JOIN people p ON p.id = d.person_id WHERE b.id = ?1",
        [debt_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if debt_archived != 0 || person_archived != 0 || amount_cents > remaining {
        return Err(invalid());
    }
    tx.execute("INSERT INTO payments(debt_id,amount_cents,paid_on,method,notes) VALUES (?1,?2,?3,?4,?5)",
        params![debt_id, amount_cents, paid_on, method.as_str(), notes])?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(id)
}
/// If a correction makes an archived settled debt unpaid, it must become visible.
fn reopen_if_outstanding(tx: &rusqlite::Transaction<'_>, debt_id: i64) -> Result<()> {
    let remaining: i64 = tx.query_row(
        "SELECT remaining_cents FROM debt_balances WHERE id = ?1",
        [debt_id], |r| r.get(0),
    )?;
    if remaining > 0 {
        tx.execute("UPDATE debts SET archived = 0 WHERE id = ?1 AND archived = 1", [debt_id])?;
        tx.execute(
            "UPDATE people SET archived = 0 WHERE id =
             (SELECT person_id FROM debts WHERE id = ?1) AND archived = 1",
            [debt_id],
        )?;
    }
    Ok(())
}

/// Reverses a payment without destroying history. Safe to repeat: second call returns false.
pub fn reverse_payment(db: &mut Connection, payment_id: i64) -> Result<bool> {
    reverse_payment_with_reason(db, payment_id, "Reversed manually")
}

pub fn reverse_payment_with_reason(
    db: &mut Connection,
    payment_id: i64,
    reason: &str,
) -> Result<bool> {
    let reason = reason.trim();
    if reason.is_empty() { return Err(invalid()); }
    let tx = db.transaction()?;
    let debt_id: Option<i64> = tx.query_row(
        "SELECT debt_id FROM payments WHERE id = ?1 AND reversed_at IS NULL",
        [payment_id], |r| r.get(0),
    ).optional()?;
    let Some(debt_id) = debt_id else { return Ok(false); };
    tx.execute(
        "UPDATE payments SET reversed_at = CURRENT_TIMESTAMP,
         reversal_reason = ?2 WHERE id = ?1 AND reversed_at IS NULL",
        params![payment_id, reason],
    )?;
    reopen_if_outstanding(&tx, debt_id)?;
    tx.commit()?;
    Ok(true)
}

/// Atomic payment correction. Original row remains reversed; a new one
/// records its replacement ID. If validation or insertion fails, none of
/// the changes (including the reversal) are committed.
pub fn replace_payment(
    db: &mut Connection,
    payment_id: i64,
    new_amount_cents: i64,
    new_paid_on: &str,
    new_method: Method,
    new_notes: &str,
    reason: &str,
) -> Result<i64> {
    if new_amount_cents <= 0 || reason.trim().is_empty() { return Err(invalid()); }
    check_date(new_paid_on)?;
    let tx = db.transaction()?;
    let old: Option<(i64, i64)> = tx.query_row(
        "SELECT debt_id, amount_cents FROM payments
         WHERE id = ?1 AND reversed_at IS NULL",
        [payment_id], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    let (debt_id, old_amount) = old.ok_or_else(invalid)?;
    let remaining: i64 = tx.query_row(
        "SELECT remaining_cents FROM debt_balances WHERE id = ?1",
        [debt_id], |r| r.get(0),
    )?;
    let available = remaining.checked_add(old_amount).ok_or_else(invalid)?;
    if new_amount_cents > available { return Err(invalid()); }
    tx.execute(
        "UPDATE payments SET reversed_at = CURRENT_TIMESTAMP,
         reversal_reason = ?2 WHERE id = ?1 AND reversed_at IS NULL",
        params![payment_id, reason.trim()],
    )?;
    tx.execute(
        "INSERT INTO payments(debt_id,amount_cents,paid_on,method,notes,replaces_payment_id)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![debt_id,new_amount_cents,new_paid_on,new_method.as_str(),new_notes,payment_id],
    )?;
    let new_id = tx.last_insert_rowid();
    reopen_if_outstanding(&tx, debt_id)?;
    tx.commit()?;
    Ok(new_id)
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
    fn correction_is_atomic_and_reopens_a_debt_when_needed() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("corrections.sqlite3")).unwrap();
        let person = create_person(&db, "Test-only Person").unwrap();
        let debt = create_debt(&db, person, Direction::IOwe, 1_000, "2026-01-01", "").unwrap();
        let payment = record_payment(&mut db, debt, 1_000, "2026-01-02", Method::Cash, "").unwrap();
        crate::catalog::set_debt_archived(&mut db, debt, true).unwrap();
        crate::catalog::set_person_archived(&mut db, person, true).unwrap();
        assert!(replace_payment(&mut db, payment, 1_001, "2026-01-02", Method::Cash, "", "wrong").is_err());
        assert_eq!(balance(&db, debt).unwrap().unwrap().remaining_cents, 0);
        let corrected = replace_payment(&mut db, payment, 700, "2026-01-04", Method::Revolut,
            "Correction", "Wrong amount").unwrap();
        assert_ne!(payment, corrected);
        assert_eq!(balance(&db, debt).unwrap().unwrap().remaining_cents, 300);
        let reopened: (i64, i64) = db.query_row(
            "SELECT d.archived, p.archived FROM debts d
             JOIN people p ON p.id = d.person_id WHERE d.id=?1",
            [debt], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        assert_eq!(reopened, (0,0));
        assert!(replace_payment(&mut db, payment, 600, "2026-01-05", Method::Cash,
            "", "second correction").is_err());
    }

    #[test]
    fn no_new_installments_on_archived_debts_or_people() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("archive-guard.sqlite3")).unwrap();
        let person = create_person(&db, "Fictional Contact").unwrap();
        let debt = create_debt(&db, person, Direction::IOwe, 1_000, "2026-01-01", "").unwrap();
        let payment = record_payment(&mut db, debt, 1_000, "2026-01-02", Method::Cash, "").unwrap();
        crate::catalog::set_debt_archived(&mut db, debt, true).unwrap();
        assert!(record_payment(&mut db, debt, 1, "2026-01-03", Method::Cash, "").is_err());
        crate::catalog::set_person_archived(&mut db, person, true).unwrap();
        assert!(record_payment(&mut db, debt, 1, "2026-01-03", Method::Cash, "").is_err());
        assert!(reverse_payment(&mut db, payment).unwrap());
        assert_eq!(balance(&db, debt).unwrap().unwrap().remaining_cents, 1_000);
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
