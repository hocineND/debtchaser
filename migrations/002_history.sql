-- Immutable snapshots for audited debt edits and archive changes.
-- Payments are preserved separately and corrected using reversed_at.
CREATE TABLE IF NOT EXISTS debt_history (
    id INTEGER PRIMARY KEY,
    debt_id INTEGER NOT NULL REFERENCES debts(id) ON DELETE RESTRICT,
    changed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    old_principal_cents INTEGER NOT NULL,
    new_principal_cents INTEGER NOT NULL,
    old_opened_on TEXT NOT NULL,
    new_opened_on TEXT NOT NULL,
    old_description TEXT NOT NULL,
    new_description TEXT NOT NULL,
    old_archived INTEGER NOT NULL,
    new_archived INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_debt_history_debt ON debt_history(debt_id, changed_at);

CREATE TRIGGER IF NOT EXISTS trg_debt_history_update
AFTER UPDATE OF principal_cents, opened_on, description, archived ON debts
WHEN OLD.principal_cents <> NEW.principal_cents
  OR OLD.opened_on <> NEW.opened_on
  OR OLD.description <> NEW.description
  OR OLD.archived <> NEW.archived
BEGIN
    INSERT INTO debt_history (
        debt_id, old_principal_cents, new_principal_cents,
        old_opened_on, new_opened_on, old_description,
        new_description, old_archived, new_archived
    ) VALUES (
        OLD.id, OLD.principal_cents, NEW.principal_cents,
        OLD.opened_on, NEW.opened_on, OLD.description,
        NEW.description, OLD.archived, NEW.archived
    );
END;
