-- Version 4: preserve older payments whose exact dates are unknown.
-- Do not manufacture dated transactions for summary-only spreadsheet amounts.
ALTER TABLE debts ADD COLUMN legacy_paid_cents INTEGER NOT NULL DEFAULT 0
    CHECK(legacy_paid_cents >= 0 AND legacy_paid_cents <= principal_cents);
ALTER TABLE debts ADD COLUMN opened_on_known INTEGER NOT NULL DEFAULT 1
    CHECK(opened_on_known IN (0,1));

DROP VIEW debt_balances;
CREATE VIEW debt_balances AS
SELECT
    d.id,
    d.person_id,
    d.direction,
    d.principal_cents,
    d.legacy_paid_cents +
        COALESCE(SUM(CASE WHEN p.reversed_at IS NULL THEN p.amount_cents ELSE 0 END), 0)
        AS paid_cents,
    d.principal_cents - d.legacy_paid_cents -
        COALESCE(SUM(CASE WHEN p.reversed_at IS NULL THEN p.amount_cents ELSE 0 END), 0)
        AS remaining_cents
FROM debts d
LEFT JOIN payments p ON p.debt_id = d.id
GROUP BY d.id;

-- Legacy migration can be committed only once, to avoid importing the same
-- spreadsheet multiple times. The digest is stored locally, not on GitHub.
CREATE TABLE legacy_workbook_import (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    sha256 TEXT NOT NULL,
    imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    debt_rows INTEGER NOT NULL,
    payment_rows INTEGER NOT NULL
);
