-- Track only a transaction fingerprint and the resulting payment ID.
-- No raw bank statements, IBANs, account numbers or counterparties are stored here.
CREATE TABLE IF NOT EXISTS imported_bank_payments (
    fingerprint TEXT PRIMARY KEY NOT NULL CHECK(length(fingerprint) = 64),
    payment_id INTEGER NOT NULL UNIQUE REFERENCES payments(id) ON DELETE RESTRICT,
    imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_imported_bank_payments_payment
ON imported_bank_payments(payment_id);
