-- Keep corrections auditable. Never overwrite or delete an original installment.
ALTER TABLE payments ADD COLUMN replaces_payment_id INTEGER REFERENCES payments(id) ON DELETE RESTRICT;
ALTER TABLE payments ADD COLUMN reversal_reason TEXT NOT NULL DEFAULT '';
CREATE UNIQUE INDEX IF NOT EXISTS idx_payments_one_replacement
    ON payments(replaces_payment_id)
    WHERE replaces_payment_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_payments_history
    ON payments(paid_on DESC, id DESC);
