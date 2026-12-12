//! Editable people/debt records and safe, sortable lists.
//! Payments are intentionally corrected by reversal + replacement (ledger.rs).
use rusqlite::{params, Connection, OptionalExtension, Result};

use crate::ledger::{self, Balance, Direction};

fn invalid() -> rusqlite::Error { rusqlite::Error::InvalidQuery }

#[derive(Debug, PartialEq, Eq)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub notes: String,
    pub archived: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DebtRow {
    pub id: i64,
    pub person_id: i64,
    pub person_name: String,
    pub direction: Direction,
    pub principal_cents: i64,
    pub paid_cents: i64,
    pub remaining_cents: i64,
    pub opened_on: String,
    pub opened_on_known: bool,
    pub legacy_paid_cents: i64,
    pub description: String,
    pub archived: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebtSort { Person, OpenedOn, Principal, Remaining }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder { Asc, Desc }

#[derive(Debug)]
pub struct DebtFilter<'a> {
    pub direction: Option<Direction>,
    pub search: Option<&'a str>,
    pub include_archived: bool,
    pub sort: DebtSort,
    pub order: SortOrder,
}

impl<'a> Default for DebtFilter<'a> {
    fn default() -> Self {
        Self {
            direction: None,
            search: None,
            include_archived: false,
            sort: DebtSort::Person,
            order: SortOrder::Asc,
        }
    }
}

pub fn list_people(db: &Connection, search: Option<&str>, include_archived: bool) -> Result<Vec<Person>> {
    let search = search.map(str::trim).filter(|s| !s.is_empty());
    let mut statement = db.prepare(
        "SELECT id, name, notes, archived FROM people
         WHERE (?1 = 1 OR archived = 0)
           AND (?2 IS NULL OR instr(lower(name), lower(?2)) > 0)
         ORDER BY name COLLATE NOCASE ASC, id ASC",
    )?;
    let rows = statement.query_map(params![include_archived, search], |r| {
        Ok(Person {
            id: r.get(0)?,
            name: r.get(1)?,
            notes: r.get(2)?,
            archived: r.get::<_, i64>(3)? != 0,
        })
    })?;
    rows.collect()
}

pub fn edit_person(db: &Connection, person_id: i64, name: &str, notes: &str) -> Result<bool> {
    let name = name.trim();
    if name.is_empty() { return Err(invalid()); }
    Ok(db.execute(
        "UPDATE people SET name = ?1, notes = ?2 WHERE id = ?3",
        params![name, notes, person_id],
    )? == 1)
}

/// People with outstanding debts cannot be archived, in either direction.
pub fn set_person_archived(db: &mut Connection, person_id: i64, archived: bool) -> Result<bool> {
    let tx = db.transaction()?;
    if archived {
        let open: i64 = tx.query_row(
            "SELECT count(*) FROM debt_balances WHERE person_id = ?1 AND remaining_cents > 0",
            [person_id], |r| r.get(0),
        )?;
        if open != 0 { return Err(invalid()); }
    }
    let affected = tx.execute(
        "UPDATE people SET archived = ?1 WHERE id = ?2",
        params![archived, person_id],
    )?;
    tx.commit()?;
    Ok(affected == 1)
}

/// Editing principal must never reduce it below already recorded payments.
pub fn edit_debt(
    db: &mut Connection,
    debt_id: i64,
    principal_cents: i64,
    opened_on: &str,
    description: &str,
) -> Result<bool> {
    if principal_cents <= 0 { return Err(invalid()); }
    let tx = db.transaction()?;
    let state: Option<(i64, String, i64)> = tx.query_row(
        "SELECT b.paid_cents, d.opened_on, d.opened_on_known
         FROM debt_balances b JOIN debts d ON d.id=b.id WHERE d.id=?1",
        [debt_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    ).optional()?;
    let Some((paid, old_date, was_known)) = state else { return Ok(false); };
    let (effective_date, date_known) = if opened_on.trim().is_empty() && was_known == 0 {
        (old_date, 0)
    } else {
        ledger::check_date(opened_on)?;
        (opened_on.to_owned(), 1)
    };
    if principal_cents < paid { return Err(invalid()); }
    // Increasing the principal of a settled archived debt can make it unpaid.
    // Automatically reactivate the debt and its person in the same transaction.
    if principal_cents > paid {
        tx.execute(
            "UPDATE people SET archived = 0
             WHERE id = (SELECT person_id FROM debts WHERE id = ?1) AND archived = 1",
            [debt_id],
        )?;
    }
    let affected = tx.execute(
        "UPDATE debts SET principal_cents = ?1, opened_on = ?2, description = ?3,
         archived = CASE WHEN ?1 > ?5 THEN 0 ELSE archived END,
         opened_on_known = ?6 WHERE id = ?4",
        params![principal_cents, effective_date, description, debt_id, paid, date_known],
    )?;
    tx.commit()?;
    Ok(affected == 1)
}

/// Hiding an unpaid debt is forbidden. Paid-off debts remain in the database
/// and in lifetime financial statistics.
pub fn set_debt_archived(db: &mut Connection, debt_id: i64, archived: bool) -> Result<bool> {
    let tx = db.transaction()?;
    let state: Option<(i64, i64)> = tx.query_row(
        "SELECT b.remaining_cents, p.archived
         FROM debt_balances b JOIN debts d ON d.id = b.id
         JOIN people p ON p.id = d.person_id WHERE d.id = ?1",
        [debt_id], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    let Some((remaining, person_archived)) = state else { return Ok(false); };
    if archived && remaining != 0 { return Err(invalid()); }
    if !archived && person_archived != 0 { return Err(invalid()); }
    let affected = tx.execute(
        "UPDATE debts SET archived = ?1 WHERE id = ?2",
        params![archived, debt_id],
    )?;
    tx.commit()?;
    Ok(affected == 1)
}

pub fn list_debts(db: &Connection, filter: &DebtFilter<'_>) -> Result<Vec<DebtRow>> {
    // Whitelist ORDER BY expressions. User-provided text is only ever bound.
    let sort = match filter.sort {
        DebtSort::Person => "p.name COLLATE NOCASE",
        DebtSort::OpenedOn => "d.opened_on",
        DebtSort::Principal => "b.principal_cents",
        DebtSort::Remaining => "b.remaining_cents",
    };
    let order = match filter.order { SortOrder::Asc => "ASC", SortOrder::Desc => "DESC" };
    // Historical spreadsheet debts have no verified opening date. Keep these
    // undated records *last*, regardless of date sort direction.
    let date_unknown_last = if matches!(filter.sort, DebtSort::OpenedOn) {
        "d.opened_on_known ASC," // known = 1, unknown = 0; invert below
    } else {
        ""
    };
    let date_unknown_last = if date_unknown_last.is_empty() {
        ""
    } else {
        "d.opened_on_known DESC,"
    };
    let sql = format!(
        "SELECT d.id,d.person_id,p.name,d.direction,b.principal_cents,b.paid_cents,
                b.remaining_cents,d.opened_on,d.description,d.archived,
                d.legacy_paid_cents,d.opened_on_known
         FROM debts d
         JOIN people p ON p.id = d.person_id
         JOIN debt_balances b ON b.id = d.id
         WHERE (?1 = 1 OR (d.archived = 0 AND p.archived = 0))
           AND (?2 IS NULL OR d.direction = ?2)
           AND (?3 IS NULL OR instr(lower(p.name || ' ' || d.description), lower(?3)) > 0)
         ORDER BY {date_unknown_last} {sort} {order}, d.id ASC"
    );
    let search = filter.search.map(str::trim).filter(|s| !s.is_empty());
    let direction = filter.direction.map(Direction::as_str);
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map(params![filter.include_archived, direction, search], |r| {
        let raw_direction: String = r.get(3)?;
        Ok(DebtRow {
            id: r.get(0)?,
            person_id: r.get(1)?,
            person_name: r.get(2)?,
            direction: Direction::from_db(&raw_direction)?,
            principal_cents: r.get(4)?,
            paid_cents: r.get(5)?,
            remaining_cents: r.get(6)?,
            opened_on: r.get(7)?,
            description: r.get(8)?,
            archived: r.get::<_, i64>(9)? != 0,
            legacy_paid_cents: r.get(10)?,
            opened_on_known: r.get::<_, i64>(11)? != 0,
        })
    })?;
    rows.collect()
}

pub fn get_balance(db: &Connection, debt_id: i64) -> Result<Option<Balance>> {
    ledger::balance(db, debt_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{create_debt, create_person, record_payment, Method};

    #[test]
    fn unknown_legacy_dates_sort_last_in_both_directions() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::storage::open(&dir.path().join("sort.sqlite3")).unwrap();
        let person = create_person(&db, "Fictional Person").unwrap();
        let old = create_debt(&db, person, Direction::IOwe, 1_000, "1970-01-01", "").unwrap();
        db.execute("UPDATE debts SET opened_on_known = 0 WHERE id = ?1", [old]).unwrap();
        let dated = create_debt(&db, person, Direction::IOwe, 2_000, "2026-03-01", "").unwrap();
        for order in [SortOrder::Asc, SortOrder::Desc] {
            let filter = DebtFilter {
                sort: DebtSort::OpenedOn, order, ..DebtFilter::default()
            };
            let rows = list_debts(&db, &filter).unwrap();
            assert_eq!(rows.iter().map(|d| d.id).collect::<Vec<_>>(), vec![dated, old]);
        }
    }

    #[test]
    fn editing_a_settled_archived_principal_reopens_the_obligation() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("reactivate.sqlite3")).unwrap();
        let person = create_person(&db, "Fictional Example").unwrap();
        let debt = create_debt(&db, person, Direction::OwedToMe, 1_000, "2026-01-01", "").unwrap();
        record_payment(&mut db, debt, 1_000, "2026-01-02", Method::Cash, "").unwrap();
        set_debt_archived(&mut db, debt, true).unwrap();
        set_person_archived(&mut db, person, true).unwrap();
        assert!(edit_debt(&mut db, debt, 2_000, "2026-01-01", "corrected principal").unwrap());
        assert_eq!(get_balance(&db, debt).unwrap().unwrap().remaining_cents, 1_000);
        let visible = list_debts(&db, &DebtFilter::default()).unwrap();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, debt);
    }

    #[test]
    fn editing_sorting_and_archiving_preserve_balances() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("catalog.sqlite3")).unwrap();
        let anna = create_person(&db, "Anna Example").unwrap();
        let zoe = create_person(&db, "Zoe Example").unwrap();
        let debt = create_debt(&db, zoe, Direction::IOwe, 10_000, "2026-01-02", "Laptop").unwrap();
        create_debt(&db, anna, Direction::OwedToMe, 5_000, "2026-01-01", "Train ticket").unwrap();

        assert!(edit_person(&db, anna, "Anna Fictional", "test").unwrap());
        assert_eq!(list_people(&db, Some("fictional"), false).unwrap().len(), 1);
        assert!(set_debt_archived(&mut db, debt, true).is_err());
        assert!(set_person_archived(&mut db, zoe, true).is_err());
        record_payment(&mut db, debt, 3_000, "2026-01-03", Method::Sparkasse, "").unwrap();
        assert!(edit_debt(&mut db, debt, 2_999, "2026-01-02", "changed").is_err());
        assert!(edit_debt(&mut db, debt, 10_000, "2026-01-02", "updated").unwrap());
        let filter = DebtFilter { sort: DebtSort::Remaining, order: SortOrder::Desc, ..DebtFilter::default() };
        let debts = list_debts(&db, &filter).unwrap();
        assert_eq!(debts[0].person_name, "Zoe Example");
        assert_eq!(debts[0].remaining_cents, 7_000);
        assert_eq!(list_debts(&db, &DebtFilter { direction: Some(Direction::OwedToMe), ..DebtFilter::default() }).unwrap().len(), 1);
        assert_eq!(list_debts(&db, &DebtFilter { search: Some("laptop"), ..DebtFilter::default() }).unwrap().len(), 0);

        record_payment(&mut db, debt, 7_000, "2026-01-05", Method::Cash, "").unwrap();
        assert!(set_debt_archived(&mut db, debt, true).unwrap());
        assert!(set_person_archived(&mut db, zoe, true).unwrap());
        assert_eq!(list_debts(&db, &DebtFilter::default()).unwrap().len(), 1);
        assert_eq!(list_debts(&db, &DebtFilter { include_archived: true, ..DebtFilter::default() }).unwrap().len(), 2);
        let audit_count: i64 = db.query_row("SELECT count(*) FROM debt_history WHERE debt_id=?1", [debt], |r| r.get(0)).unwrap();
        assert!(audit_count >= 2);
    }
}
