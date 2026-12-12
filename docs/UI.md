# Desktop UI — first native milestone

The application targets **Iced 0.14** and runs entirely locally on Windows.

- **Overview:** separate lifetime amounts owed, receivable, paid, received.
- **People:** search, add, and archive contacts (archiving an open debt is rejected).
- **Debts:** searchable, sortable debts in both directions. Add a debt to an existing person.
- **Installments:** select a debt and record a partial payment using DD.MM.YYYY and a payment method.
- **Data safety:** SQLite is stored in the user's Windows AppData, never inside this public checkout.
- **No automatic payments, netting, or bank access.**
- **No data is deleted when archiving.**

This is uncompiled source code. Compilation, UI verification, and test execution are postponed until the planned v1 release candidate.
