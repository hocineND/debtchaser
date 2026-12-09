CREATE TABLE IF NOT EXISTS people (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK(length(trim(name)) > 0),
    notes TEXT NOT NULL DEFAULT '',
    archived INTEGER NOT NULL DEFAULT 0 CHECK(archived IN (0,1)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE IF NOT EXISTS debts (
    id INTEGER PRIMARY KEY,
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE RESTRICT,
    direction TEXT NOT NULL CHECK(direction IN ('i_owe', 'owed_to_me')),
    principal_cents INTEGER NOT NULL CHECK(principal_cents > 0),
    currency TEXT NOT NULL DEFAULT 'EUR' CHECK(currency = 'EUR'),
    opened_on TEXT NOT NULL CHECK(opened_on GLOB '????-??-??'),
    description TEXT NOT NULL DEFAULT '',
    archived INTEGER NOT NULL DEFAULT 0 CHECK(archived IN (0,1)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE IF NOT EXISTS payments (
    id INTEGER PRIMARY KEY,
    debt_id INTEGER NOT NULL REFERENCES debts(id) ON DELETE RESTRICT,
    amount_cents INTEGER NOT NULL CHECK(amount_cents > 0),
    paid_on TEXT NOT NULL CHECK(paid_on GLOB '????-??-??'),
    method TEXT NOT NULL CHECK(method IN ('sparkasse','revolut','cash','other')),
    notes TEXT NOT NULL DEFAULT '',
    reversed_at TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_debts_person ON debts(person_id);
CREATE INDEX IF NOT EXISTS idx_payments_debt_date ON payments(debt_id,paid_on);
CREATE VIEW IF NOT EXISTS debt_balances AS
SELECT d.id, d.person_id, d.direction, d.principal_cents,
       COALESCE(SUM(CASE WHEN p.reversed_at IS NULL THEN p.amount_cents ELSE 0 END),0) AS paid_cents,
       d.principal_cents - COALESCE(SUM(CASE WHEN p.reversed_at IS NULL THEN p.amount_cents ELSE 0 END),0) AS remaining_cents
FROM debts d LEFT JOIN payments p ON p.debt_id=d.id
GROUP BY d.id;
