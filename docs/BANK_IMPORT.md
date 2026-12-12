# Sparkasse CSV-CAMT import — safety design

**Status:** source implemented; Windows compilation and live-format verification deferred to v1.

## Workflow

1. Open Import / Export → Choose Sparkasse CSV-CAMT.
2. Select a local CSV export. The file is parsed **offline in memory**, without saving its raw contents into the app's database or source checkout.
3. Review each bank row. Debit (negative amount) can only match **I owe** debts; credit (positive) can only match **Owed to me** debts.
4. The importer may **suggest** an exact counterparty-to-contact match with enough outstanding balance. Suggestions are never selected or approved automatically.
5. For each intended installment, **manually choose the debt**. Leave all unrelated transactions unselected.
6. If the same debt already has a dated payment for this amount on this date, a separate explicit override is required.
7. If the debt has **undated historical opening repayments**, a separate acknowledgement is required: that bank payment might already be included in the opening total.
8. Select **Review selected payments** and then **Confirm and record selected payments**. These are separate actions.

No payments are inserted during preview or selection. Saving is atomic: a failed row rejects the entire selected group. Duplicate fingerprints are checked both during preview and again inside the save transaction.

## Formats

- Supports semicolon-delimited Sparkasse CSV-CAMT exports, with recognized date, signed EUR amount, counterparty and reference column variants.
- Accepts UTF-8 / UTF-8 BOM; falls back to Windows-1252 for legacy exports.
- Amounts and balances use **integer euro cents**, not floating-point calculations.
- Detects duplicate transactions within a CSV and repeats of records previously accepted by DebtChaser.
- Transactions not confirmed as **booked**, or explicitly listed in a non-EUR currency, cannot be imported.
- Rejects CSV files without a recognizable date/amount header or explicit EUR amount/currency evidence.
- Limits files to 8 MB and at most 10,000 transaction records.
- Date recorded for installments is **booking date**, not value date.

## Privacy and deduplication

The local SQLite table stores only **SHA-256 transaction fingerprints** linked to DebtChaser payment IDs. A fingerprint considers the transaction's account identifier when present, dates, amount, counterparty, IBAN/reference, purpose and booking type. Neither a full raw statement nor IBAN/account columns are stored in the fingerprint table.

The installment's ordinary notes field can contain the payment-purpose text so the user can recognize the repayment locally. No financial record is sent to GitHub or any external service.

**Limitations:** A fingerprint is not an authoritative bank transaction ID, so two genuinely separate transfers with all identical fields can be flagged as duplicates. Conversely, modified bank export fields can produce different fingerprints. Manual duplicate review remains necessary. An existing payment with a different date or amount may not be detected.

This does **not** connect to Sparkasse online banking, access credentials, initiate transfers, or automatically assign any bank spending to a debt.

## Required first-build checks

- Verify representative **fictional** CSV-CAMT V8/V2 fixtures with real exported *header shapes* (no actual account details).
- Validate UTF-8 and older Windows-1252 exports, accented names, semicolon quoting, BOM, dates, thousand separators and negative amounts.
- Verify re-import, duplicate-within-file, manual payment collision and undated opening balance warning.
- Verify no repayments are written before confirmation and no partial writes on error.
- Test bank reversals, corrections and import fingerprint retention.
- Check keyboard focus, layout on narrow Windows windows, dark/light themes, accessibility and performance for large previews.
- Verify all financial data remains outside the public GitHub repository.

Reference: Sparkasse online-banking turnover export documentation, and public CSV-CAMT parser examples. Header compatibility must be confirmed against current fixtures at v1.
