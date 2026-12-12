//! Dashboard figures keep payables and receivables separate; they are never netted.
use rusqlite::{Connection, Result};
use crate::ledger::Direction;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DirectionTotals {
    pub principal_cents: i64,
    pub paid_cents: i64,
    pub remaining_cents: i64,
    pub debt_count: i64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Dashboard {
    pub i_owe: DirectionTotals,
    pub owed_to_me: DirectionTotals,
}

/// Lifetime totals include archived settled debts, preserving financial history.
pub fn totals(db: &Connection) -> Result<Dashboard> {
    let mut statement = db.prepare(
        "SELECT d.direction, count(*), COALESCE(sum(b.principal_cents), 0),
                COALESCE(sum(b.paid_cents), 0), COALESCE(sum(b.remaining_cents), 0)
         FROM debts d JOIN debt_balances b ON b.id = d.id
         GROUP BY d.direction"
    )?;
    let rows = statement.query_map([], |r| {
        let direction: String = r.get(0)?;
        Ok((Direction::from_db(&direction)?, DirectionTotals {
            debt_count: r.get(1)?,
            principal_cents: r.get(2)?,
            paid_cents: r.get(3)?,
            remaining_cents: r.get(4)?,
        }))
    })?;
    let mut result = Dashboard::default();
    for row in rows {
        let (direction, totals) = row?;
        match direction {
            Direction::IOwe => result.i_owe = totals,
            Direction::OwedToMe => result.owed_to_me = totals,
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{create_debt, create_person, record_payment, Method};

    #[test]
    fn empty_and_mixed_direction_totals() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(&dir.path().join("dashboard.sqlite3")).unwrap();
        assert_eq!(totals(&db).unwrap(), Dashboard::default());
        let person = create_person(&db, "Fictional Person").unwrap();
        let outgoing = create_debt(&db, person, Direction::IOwe, 10_000, "2026-12-01", "").unwrap();
        let incoming = create_debt(&db, person, Direction::OwedToMe, 4_000, "2026-12-01", "").unwrap();
        record_payment(&mut db, outgoing, 2_500, "2026-12-02", Method::Cash, "").unwrap();
        record_payment(&mut db, incoming, 500, "2026-12-03", Method::Revolut, "").unwrap();
        let t = totals(&db).unwrap();
        assert_eq!(t.i_owe.remaining_cents, 7_500);
        assert_eq!(t.owed_to_me.remaining_cents, 3_500);
        assert_eq!(t.i_owe.debt_count, 1);
        assert_eq!(t.owed_to_me.paid_cents, 500);
    }
}
