//! Read-only payment history; corrections are performed atomically in ledger.rs.
use rusqlite::{params, Connection, Result};
use crate::ledger::{Direction, Method};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentRow {
    pub id: i64,
    pub debt_id: i64,
    pub person_name: String,
    pub direction: Direction,
    pub amount_cents: i64,
    pub paid_on: String,
    pub method: Method,
    pub notes: String,
    pub reversed_at: Option<String>,
    pub reversal_reason: String,
    pub replaces_payment_id: Option<i64>,
}

/// Returns all payments newest-first, retaining reversed records when requested.
/// The optional debt selector is bound; no user input is interpolated into SQL.
pub fn list_payments(
    db: &Connection,
    debt_id: Option<i64>,
    include_reversed: bool,
) -> Result<Vec<PaymentRow>> {
    let mut statement = db.prepare(
        "SELECT pay.id,pay.debt_id,p.name,d.direction,pay.amount_cents,pay.paid_on,
                pay.method,pay.notes,pay.reversed_at,pay.reversal_reason,pay.replaces_payment_id
         FROM payments pay
         JOIN debts d ON d.id=pay.debt_id
         JOIN people p ON p.id=d.person_id
         WHERE (?1 IS NULL OR pay.debt_id=?1)
           AND (?2=1 OR pay.reversed_at IS NULL)
         ORDER BY pay.paid_on DESC,pay.id DESC"
    )?;
    let rows = statement.query_map(params![debt_id, include_reversed], |row| {
        let raw_direction: String = row.get(3)?;
        let raw_method: String = row.get(6)?;
        Ok(PaymentRow {
            id: row.get(0)?,
            debt_id: row.get(1)?,
            person_name: row.get(2)?,
            direction: Direction::from_db(&raw_direction)?,
            amount_cents: row.get(4)?,
            paid_on: row.get(5)?,
            method: Method::from_db(&raw_method)?,
            notes: row.get(7)?,
            reversed_at: row.get(8)?,
            reversal_reason: row.get(9)?,
            replaces_payment_id: row.get(10)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{create_person, create_debt, record_payment, replace_payment};

    #[test]
    fn history_retains_reversed_and_replacement_payments() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("history.sqlite3")).unwrap();
        let person = create_person(&db, "Fictional Example").unwrap();
        let debt = create_debt(&db, person, Direction::IOwe, 15_000, "2026-03-01", "").unwrap();
        let id = record_payment(&mut db, debt, 2_000, "2026-03-02", Method::Cash, "first").unwrap();
        let new_id = replace_payment(&mut db, id, 3_000, "2026-03-04", Method::Revolut, "corrected", "Mistaken amount").unwrap();
        assert_ne!(id, new_id);
        let all = list_payments(&db, Some(debt), true).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].replaces_payment_id, Some(id));
        assert_eq!(all[0].amount_cents, 3_000);
        assert_eq!(all[1].reversal_reason, "Mistaken amount");
        assert!(all[1].reversed_at.is_some());
        assert_eq!(list_payments(&db, Some(debt), false).unwrap().len(), 1);
    }
}
