//! Native Windows interface. All screens load real SQLite records; no sample financial data.
use std::{fmt, collections::BTreeMap, path::PathBuf};
use iced::{Element, Length, Theme};
use iced::widget::{
    button, column, container, pick_list, row, scrollable, text, text_input, Column,
};
use rusqlite::Connection;

use crate::{
    catalog::{self, DebtFilter, DebtRow, DebtSort, Person, SortOrder},
    dashboard::{self, Dashboard},
    history::{self, PaymentRow},
    ledger::{self, Direction, Method},
    bank, legacy, export, locale, storage, recovery,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page { Overview, People, Debts, Transactions, ImportExport, Backups }

#[derive(Debug, Clone, PartialEq, Eq)]
struct PersonChoice { id: i64, name: String }
impl fmt::Display for PersonChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.name) }
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct BankDebtChoice { id: i64, label: String }
impl fmt::Display for BankDebtChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.label) }
}
#[derive(Debug, Clone, Copy)]
struct BankSelection {
    debt_id: i64,
    possible_manual_duplicate: bool,
    allow_manual_duplicate: bool,
    has_legacy_opening_paid: bool,
    allow_legacy_overlap: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaymentMethod { Sparkasse, Revolut, Cash, Other }
impl fmt::Display for PaymentMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sparkasse => "Sparkasse",
            Self::Revolut => "Revolut",
            Self::Cash => "Cash",
            Self::Other => "Other",
        })
    }
}
impl From<Method> for PaymentMethod {
    fn from(value: Method) -> Self {
        match value {
            Method::Sparkasse => Self::Sparkasse,
            Method::Revolut => Self::Revolut,
            Method::Cash => Self::Cash,
            Method::Other => Self::Other,
        }
    }
}
impl From<PaymentMethod> for Method {
    fn from(value: PaymentMethod) -> Self {
        match value {
            PaymentMethod::Sparkasse => Method::Sparkasse,
            PaymentMethod::Revolut => Method::Revolut,
            PaymentMethod::Cash => Method::Cash,
            PaymentMethod::Other => Method::Other,
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Navigate(Page),
    ToggleTheme,
    Refresh,
    DismissNotice,
    PersonSearch(String),
    DebtSearch(String),
    ToggleArchived,
    PersonDraft(String),
    SavePerson,
    SetPersonArchived(i64, bool),
    StartPersonEdit(i64),
    PersonEditName(String),
    PersonEditNotes(String),
    SavePersonEdit,
    CancelPersonEdit,
    ChoosePerson(PersonChoice),
    ChooseDirection(Direction),
    DebtAmount(String),
    DebtDate(String),
    DebtDescription(String),
    SaveDebt,
    ChangeSort(DebtSort),
    SelectDebt(i64),
    PaymentAmount(String),
    PaymentDate(String),
    ChoosePaymentMethod(PaymentMethod),
    SavePayment,
    SetDebtArchived(i64, bool),
    StartDebtEdit(i64),
    DebtEditAmount(String),
    DebtEditDate(String),
    DebtEditDescription(String),
    SaveDebtEdit,
    CancelDebtEdit,
    PaymentNotes(String),
    HistorySearch(String),
    ToggleReversed,
    StartCorrection(i64),
    CorrectionAmount(String),
    CorrectionDate(String),
    CorrectionNotes(String),
    CorrectionReason(String),
    CorrectionMethod(PaymentMethod),
    SaveCorrection,
    CancelCorrection,
    RequestReversal(i64),
    ReversalReason(String),
    ConfirmReversal,
    CancelReversal,
    LoadLegacy,
    ConfirmLegacy,
    DiscardLegacy,
    ExportDebts,
    ExportPayments,
    LoadBank,
    DiscardBank,
    ChooseBankDebt(usize, BankDebtChoice),
    ClearBankDebt(usize),
    ToggleBankManualOverride(usize),
    ToggleBankLegacyOverride(usize),
    ReviewBankApprovals,
    CancelBankApprovals,
    ConfirmBankApprovals,
    ShowMoreBankRows,
    BackupNow,
    SaveBackupAs,
    ChooseRestore,
    CancelRestorePreview,
    StageRestore,
    CancelPendingRestore,
}

pub fn run() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("DebtChaser")
        .theme(App::theme)
        .run()
}

struct App {
    db: Option<Connection>,
    database_path: Option<PathBuf>,
    backups: Vec<recovery::BackupInfo>,
    restore_candidate: Option<(PathBuf, recovery::BackupSummary)>,
    restore_pending: bool,
    page: Page,
    dark: bool,
    notice: Option<String>,
    people: Vec<Person>,
    debts: Vec<DebtRow>,
    payments: Vec<PaymentRow>,
    summary: Dashboard,
    people_search: String,
    debts_search: String,
    show_archived: bool,
    sort: DebtSort,
    sort_order: SortOrder,
    person_draft: String,
    editing_person: Option<i64>,
    person_edit_name: String,
    person_edit_notes: String,
    selected_person: Option<PersonChoice>,
    direction: Direction,
    debt_amount: String,
    debt_date: String,
    debt_description: String,
    selected_debt: Option<i64>,
    editing_debt: Option<i64>,
    debt_edit_amount: String,
    debt_edit_date: String,
    debt_edit_description: String,
    payment_amount: String,
    payment_date: String,
    payment_notes: String,
    payment_method: PaymentMethod,
    history_search: String,
    show_reversed: bool,
    correcting_payment: Option<i64>,
    correction_amount: String,
    correction_date: String,
    correction_notes: String,
    correction_reason: String,
    correction_method: PaymentMethod,
    pending_reversal: Option<i64>,
    reversal_reason: String,
    import_preview: Option<legacy::Preview>,
    bank_preview: Option<bank::Preview>,
    bank_debts: Vec<DebtRow>,
    bank_selected: BTreeMap<usize, BankSelection>,
    bank_confirming: bool,
    bank_show_count: usize,
}

impl App {
    fn new() -> Self {
        let opened: Result<(Connection, PathBuf, bool, Option<String>), String> = (|| {
            let path = storage::default_database_path().map_err(|e| e.to_string())?;
            let result = recovery::apply_pending(&path);
            if result.is_err() && !path.exists() {
                return Err(format!("Your existing database could not be recovered: {}",
                    result.err().unwrap_or_default()));
            }
            let db = storage::open(&path).map_err(|e| e.to_string())?;
            let mut messages = Vec::new();
            match result {
                Ok(true) => messages.push("A previously queued restore was applied successfully.".to_owned()),
                Ok(false) => {},
                Err(error) => messages.push(format!("Restore warning: {error}")),
            }
            if let Err(error) = recovery::auto_backup(&db, &path) {
                messages.push(format!("Automatic backup warning: {error}"));
            }
            let pending = recovery::is_restore_pending(&path);
            Ok((db, path, pending, if messages.is_empty() {
                None
            } else {
                Some(messages.join("  "))
            }))
        })();
        let (db, database_path, restore_pending, notice) = match opened {
            Ok((db, path, pending, notice)) => (Some(db), Some(path), pending, notice),
            Err(error) => (None, None, false,
                Some(format!("Could not open your local database: {error}"))),
        };
        let mut app = Self {
            db,
            database_path,
            backups: Vec::new(),
            restore_candidate: None,
            restore_pending,
            page: Page::Overview,
            dark: false,
            notice,
            people: Vec::new(),
            debts: Vec::new(),
            payments: Vec::new(),
            summary: Dashboard::default(),
            people_search: String::new(),
            debts_search: String::new(),
            show_archived: false,
            sort: DebtSort::Person,
            sort_order: SortOrder::Asc,
            person_draft: String::new(),
            editing_person: None,
            person_edit_name: String::new(),
            person_edit_notes: String::new(),
            selected_person: None,
            direction: Direction::IOwe,
            debt_amount: String::new(),
            debt_date: String::new(),
            debt_description: String::new(),
            selected_debt: None,
            editing_debt: None,
            debt_edit_amount: String::new(),
            debt_edit_date: String::new(),
            debt_edit_description: String::new(),
            payment_amount: String::new(),
            payment_date: String::new(),
            payment_notes: String::new(),
            payment_method: PaymentMethod::Sparkasse,
            history_search: String::new(),
            show_reversed: false,
            correcting_payment: None,
            correction_amount: String::new(),
            correction_date: String::new(),
            correction_notes: String::new(),
            correction_reason: String::new(),
            correction_method: PaymentMethod::Sparkasse,
            pending_reversal: None,
            reversal_reason: String::new(),
            import_preview: None,
            bank_preview: None,
            bank_debts: Vec::new(),
            bank_selected: BTreeMap::new(),
            bank_confirming: false,
            bank_show_count: 40,
        };
        app.reload();
        app.refresh_backups();
        app
    }

    fn theme(&self) -> Theme {
        if self.dark { Theme::Dark } else { Theme::Light }
    }

    fn reload(&mut self) {
        let Some(db) = self.db.as_ref() else { return };
        let filter = DebtFilter {
            direction: None,
            search: Some(&self.debts_search),
            include_archived: self.show_archived,
            sort: self.sort,
            order: self.sort_order,
        };
        let result: rusqlite::Result<(Vec<Person>, Vec<DebtRow>, Dashboard, Vec<PaymentRow>, Vec<DebtRow>)> = (|| {
            Ok((
                catalog::list_people(db, None, true)?,
                catalog::list_debts(db, &filter)?,
                dashboard::totals(db)?,
                history::list_payments(db, None, true)?,
                catalog::list_debts(db, &DebtFilter::default())?,
            ))
        })();
        match result {
            Ok((people, debts, summary, payments, bank_debts)) => {
                let chosen_id = self.selected_person.as_ref().map(|p| p.id);
                self.people = people;
                self.debts = debts;
                self.payments = payments;
                self.summary = summary;
                self.bank_debts = bank_debts;
                self.selected_person = chosen_id.and_then(|id|
                    self.people.iter().find(|person| person.id == id && !person.archived)
                        .map(|person| PersonChoice {
                            id: person.id,
                            name: person.name.clone(),
                        })
                );
                if self.selected_debt.is_some()
                    && !self.debts.iter().any(|debt| Some(debt.id) == self.selected_debt) {
                    self.selected_debt = None;
                }
            }
            Err(error) => self.notice = Some(format!("Failed to read local data: {error}")),
        }
    }

    fn refresh_backups(&mut self) {
        if let Some(path) = self.database_path.as_ref() {
            match recovery::list_backups(path) {
                Ok(backups) => self.backups = backups,
                Err(error) => self.notice = Some(format!("Could not list local backups: {error}")),
            }
        }
    }

    fn backup_after_change(&mut self) -> Option<String> {
        let (Some(db), Some(path)) = (self.db.as_ref(), self.database_path.as_ref()) else {
            return Some("Local database is unavailable; no backup was created".into());
        };
        match recovery::auto_backup(db, path) {
            Ok(Some(_)) => { self.refresh_backups(); None }
            Ok(None) => None,
            Err(error) => Some(error),
        }
    }

    fn finish(&mut self, result: Result<(), String>, confirmation: &'static str) -> bool {
        match result {
            Ok(()) => {
                self.reload();
                let backup_warning = self.backup_after_change();
                self.notice = Some(match backup_warning {
                    None => confirmation.into(),
                    Some(error) => format!("{confirmation} Warning: automatic backup failed: {error}"),
                });
                true
            }
            Err(error) => {
                self.notice = Some(error);
                false
            }
        }
    }

    fn update(&mut self, message: Message) {
        if self.restore_pending && matches!(&message,
            Message::SavePerson
                | Message::SetPersonArchived(..)
                | Message::SavePersonEdit
                | Message::SaveDebt
                | Message::SetDebtArchived(..)
                | Message::SaveDebtEdit
                | Message::SavePayment
                | Message::SaveCorrection
                | Message::ConfirmReversal
                | Message::ConfirmLegacy
                | Message::ConfirmBankApprovals
        ) {
            self.notice = Some(
                "A database restore is queued. Restart DebtChaser or cancel the pending restore before editing records.".into()
            );
            return;
        }
        match message {
            Message::Navigate(page) => {
                self.page = page;
                if page == Page::Backups { self.refresh_backups(); }
            }
            Message::ToggleTheme => self.dark = !self.dark,
            Message::DismissNotice => self.notice = None,
            Message::Refresh => {
                self.reload();
                self.refresh_backups();
            },
            Message::PersonSearch(value) => self.people_search = value,
            Message::DebtSearch(value) => {
                self.debts_search = value;
                self.reload();
            }
            Message::ToggleArchived => {
                self.show_archived = !self.show_archived;
                self.reload();
            }
            Message::PersonDraft(value) => self.person_draft = value,
            Message::SavePerson => {
                let result = self.db.as_ref().ok_or_else(|| "Database unavailable".to_owned())
                    .and_then(|db| ledger::create_person(db, &self.person_draft)
                        .map(|_| ()).map_err(|e| format!("Could not add person: {e}")));
                if self.finish(result, "Person added.") { self.person_draft.clear(); }
            }
            Message::SetPersonArchived(id, archived) => {
                let result = self.db.as_mut().ok_or_else(|| "Database unavailable".to_owned())
                    .and_then(|db| catalog::set_person_archived(db, id, archived)
                        .map(|_| ()).map_err(|e| format!("Cannot change person archive status (open debts must remain visible): {e}")));
                self.finish(result, "Person updated.");
            }
            Message::StartPersonEdit(id) => {
                if let Some(person) = self.people.iter().find(|p| p.id == id) {
                    self.editing_person = Some(id);
                    self.person_edit_name = person.name.clone();
                    self.person_edit_notes = person.notes.clone();
                }
            }
            Message::PersonEditName(value) => self.person_edit_name = value,
            Message::PersonEditNotes(value) => self.person_edit_notes = value,
            Message::CancelPersonEdit => self.editing_person = None,
            Message::SavePersonEdit => {
                let result = (|| {
                    let id = self.editing_person.ok_or_else(|| "Choose a person to edit.".to_owned())?;
                    let db = self.db.as_ref().ok_or_else(|| "Database unavailable".to_owned())?;
                    let changed = catalog::edit_person(db, id, &self.person_edit_name, &self.person_edit_notes)
                        .map_err(|e| format!("Could not update person: {e}"))?;
                    if !changed { return Err("Person no longer exists.".to_owned()); }
                    Ok(())
                })();
                if self.finish(result, "Person changes saved.") { self.editing_person = None; }
            }
            Message::ChoosePerson(person) => self.selected_person = Some(person),
            Message::ChooseDirection(value) => self.direction = value,
            Message::DebtAmount(value) => self.debt_amount = value,
            Message::DebtDate(value) => self.debt_date = value,
            Message::DebtDescription(value) => self.debt_description = value,
            Message::SaveDebt => {
                let result = (|| {
                    let person_id = self.selected_person.as_ref()
                        .map(|p| p.id).ok_or_else(|| "Choose a person first.".to_owned())?;
                    let amount = locale::euro_cents(&self.debt_amount).map_err(str::to_owned)?;
                    let date = locale::iso_date(&self.debt_date).map_err(str::to_owned)?;
                    let db = self.db.as_ref().ok_or_else(|| "Database unavailable".to_owned())?;
                    ledger::create_debt(db, person_id, self.direction, amount, &date, &self.debt_description)
                        .map(|_| ()).map_err(|e| format!("Could not create debt: {e}"))
                })();
                if self.finish(result, "Debt created.") {
                    self.debt_amount.clear();
                    self.debt_date.clear();
                    self.debt_description.clear();
                }
            }
            Message::ChangeSort(sort) => {
                if self.sort == sort {
                    self.sort_order = match self.sort_order {
                        SortOrder::Asc => SortOrder::Desc,
                        SortOrder::Desc => SortOrder::Asc,
                    };
                } else {
                    self.sort = sort;
                    self.sort_order = SortOrder::Asc;
                }
                self.reload();
            }
            Message::StartDebtEdit(id) => {
                if let Some(debt) = self.debts.iter().find(|d| d.id == id) {
                    self.editing_debt = Some(id);
                    self.debt_edit_amount = locale::euro(debt.principal_cents);
                    self.debt_edit_date = if debt.opened_on_known {
                        locale::german_date(&debt.opened_on)
                    } else { String::new() };
                    self.debt_edit_description = debt.description.clone();
                }
            }
            Message::DebtEditAmount(value) => self.debt_edit_amount = value,
            Message::DebtEditDate(value) => self.debt_edit_date = value,
            Message::DebtEditDescription(value) => self.debt_edit_description = value,
            Message::CancelDebtEdit => self.editing_debt = None,
            Message::SaveDebtEdit => {
                let result = (|| {
                    let id = self.editing_debt.ok_or_else(|| "Choose a debt to edit.".to_owned())?;
                    let amount = locale::euro_cents(&self.debt_edit_amount).map_err(str::to_owned)?;
                    let date = locale::iso_date(&self.debt_edit_date).map_err(str::to_owned)?;
                    let db = self.db.as_mut().ok_or_else(|| "Database unavailable".to_owned())?;
                    let changed = catalog::edit_debt(db, id, amount, &date, &self.debt_edit_description)
                        .map_err(|e| format!("Debt change rejected. Original amount cannot be less than payments: {e}"))?;
                    if !changed { return Err("Debt no longer exists.".to_owned()); }
                    Ok(())
                })();
                if self.finish(result, "Debt changes saved.") { self.editing_debt = None; }
            }
            Message::SelectDebt(id) => self.selected_debt = Some(id),
            Message::PaymentAmount(value) => self.payment_amount = value,
            Message::PaymentDate(value) => self.payment_date = value,
            Message::PaymentNotes(value) => self.payment_notes = value,
            Message::ChoosePaymentMethod(method) => self.payment_method = method,
            Message::SavePayment => {
                let result = (|| {
                    let debt_id = self.selected_debt.ok_or_else(|| "Choose a debt first.".to_owned())?;
                    let amount = locale::euro_cents(&self.payment_amount).map_err(str::to_owned)?;
                    let date = locale::iso_date(&self.payment_date).map_err(str::to_owned)?;
                    let db = self.db.as_mut().ok_or_else(|| "Database unavailable".to_owned())?;
                    ledger::record_payment(db, debt_id, amount, &date, self.payment_method.into(), &self.payment_notes)
                        .map(|_| ()).map_err(|e| format!("Payment not saved (check the remaining balance): {e}"))
                })();
                if self.finish(result, "Installment recorded.") {
                    self.payment_amount.clear();
                    self.payment_date.clear();
                    self.payment_notes.clear();
                }
            }
            Message::SetDebtArchived(id, archived) => {
                let result = self.db.as_mut().ok_or_else(|| "Database unavailable".to_owned())
                    .and_then(|db| catalog::set_debt_archived(db, id, archived)
                        .map(|_| ()).map_err(|e| format!("Cannot archive an unpaid debt: {e}")));
                self.finish(result, "Debt updated.");
            }
            Message::HistorySearch(value) => self.history_search = value,
            Message::ToggleReversed => self.show_reversed = !self.show_reversed,
            Message::StartCorrection(id) => {
                if let Some(payment) = self.payments.iter().find(|p| p.id == id && p.reversed_at.is_none()) {
                    self.correcting_payment = Some(id);
                    self.correction_amount = locale::euro(payment.amount_cents);
                    self.correction_date = locale::german_date(&payment.paid_on);
                    self.correction_notes = payment.notes.clone();
                    self.correction_method = payment.method.into();
                    self.correction_reason.clear();
                    self.pending_reversal = None;
                }
            }
            Message::CorrectionAmount(value) => self.correction_amount = value,
            Message::CorrectionDate(value) => self.correction_date = value,
            Message::CorrectionNotes(value) => self.correction_notes = value,
            Message::CorrectionReason(value) => self.correction_reason = value,
            Message::CorrectionMethod(value) => self.correction_method = value,
            Message::CancelCorrection => self.correcting_payment = None,
            Message::SaveCorrection => {
                let result = (|| {
                    let payment = self.correcting_payment.ok_or_else(|| "Choose a payment.".to_owned())?;
                    let amount = locale::euro_cents(&self.correction_amount).map_err(str::to_owned)?;
                    let date = locale::iso_date(&self.correction_date).map_err(str::to_owned)?;
                    if self.correction_reason.trim().is_empty() {
                        return Err("A correction reason is required for the audit history.".to_owned());
                    }
                    let db = self.db.as_mut().ok_or_else(|| "Database unavailable".to_owned())?;
                    ledger::replace_payment(db, payment, amount, &date,
                        self.correction_method.into(), &self.correction_notes, &self.correction_reason)
                        .map(|_| ()).map_err(|e| format!("Correction rejected; no changes were saved: {e}"))
                })();
                if self.finish(result, "Payment corrected; original record preserved.") {
                    self.correcting_payment = None;
                    self.correction_reason.clear();
                }
            }
            Message::RequestReversal(id) => {
                if self.payments.iter().any(|p| p.id == id && p.reversed_at.is_none()) {
                    self.pending_reversal = Some(id);
                    self.reversal_reason.clear();
                    self.correcting_payment = None;
                }
            }
            Message::ReversalReason(value) => self.reversal_reason = value,
            Message::CancelReversal => self.pending_reversal = None,
            Message::ConfirmReversal => {
                let result = (|| {
                    let id = self.pending_reversal.ok_or_else(|| "Choose a payment.".to_owned())?;
                    if self.reversal_reason.trim().is_empty() {
                        return Err("Please explain why this payment is being reversed.".to_owned());
                    }
                    let db = self.db.as_mut().ok_or_else(|| "Database unavailable".to_owned())?;
                    let changed = ledger::reverse_payment_with_reason(db, id, &self.reversal_reason)
                        .map_err(|e| format!("Could not reverse payment: {e}"))?;
                    if !changed { return Err("Payment is already reversed or missing.".to_owned()); }
                    Ok(())
                })();
                if self.finish(result, "Payment reversed; original record preserved.") {
                    self.pending_reversal = None;
                    self.reversal_reason.clear();
                }
            }
            Message::LoadLegacy => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("OnlyOffice / Excel", &["xlsx", "ods"])
                    .pick_file() {
                    match legacy::preview(&path) {
                        Ok(preview) => {
                            let count = preview.warnings.len();
                            self.import_preview = Some(preview);
                            self.notice = Some(format!(
                                "Local review ready. {count} reconciliation warnings. Nothing has been imported."
                            ));
                        }
                        Err(error) => {
                            self.import_preview = None;
                            self.notice = Some(format!("Workbook not loaded: {error}"));
                        }
                    }
                }
            }
            Message::DiscardLegacy => {
                self.import_preview = None;
                self.notice = Some("Import preview discarded. Your database was not changed.".into());
            }
            Message::ConfirmLegacy => {
                let result = (|| {
                    let preview = self.import_preview.as_ref()
                        .ok_or_else(|| "Choose a workbook to preview first.".to_owned())?;
                    let db = self.db.as_mut()
                        .ok_or_else(|| "Local database is unavailable.".to_owned())?;
                    let path = self.database_path.as_ref()
                        .ok_or_else(|| "Local database path is unavailable.".to_owned())?;
                    recovery::backup_now(db, path)
                        .map_err(|e| format!("Import cancelled: pre-import safety backup failed: {e}"))?;
                    legacy::commit(db, preview)
                })();
                match result {
                    Ok((debts, payments)) => {
                        self.import_preview = None;
                        self.reload();
                        let warning = self.backup_after_change();
                        self.refresh_backups();
                        self.notice = Some(format!(
                            "Imported {debts} debts and {payments} dated payments. Older undated payments stay as opening balances.{}",
                            warning.map(|error| format!(" Backup warning: {error}"))
                                .unwrap_or_default()
                        ));
                    }
                    Err(error) => self.notice = Some(format!("Nothing imported: {error}")),
                }
            }
            Message::ExportDebts => self.export_csv(true),
            Message::ExportPayments => self.export_csv(false),
            Message::LoadBank => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Sparkasse CSV-CAMT", &["csv"])
                    .pick_file() {
                    let result = self.db.as_ref()
                        .ok_or_else(|| "Local database is unavailable".to_owned())
                        .and_then(|db| bank::preview(db, &path));
                    self.bank_selected.clear();
                    self.bank_confirming = false;
                    self.bank_show_count = 40;
                    match result {
                        Ok(preview) => {
                            let available = preview.rows.iter().filter(|r| r.selectable()).count();
                            self.notice = Some(format!(
                                "Bank CSV reviewed locally: {available} eligible rows. Nothing was imported."
                            ));
                            self.bank_preview = Some(preview);
                        }
                        Err(error) => {
                            self.bank_preview = None;
                            self.notice = Some(format!("Bank file rejected: {error}"));
                        }
                    }
                }
            }
            Message::DiscardBank => {
                self.bank_preview = None;
                self.bank_selected.clear();
                self.bank_confirming = false;
                self.notice = Some("Bank preview discarded without recording a payment.".into());
            }
            Message::ChooseBankDebt(index, choice) => {
                let row = self.bank_preview.as_ref()
                    .and_then(|preview| preview.rows.iter().find(|r| r.index == index));
                let candidate = self.bank_debts.iter().find(|debt|
                    debt.id == choice.id && !debt.archived
                );
                match (row, candidate, self.db.as_ref()) {
                    (Some(row), Some(debt), Some(db)) if row.selectable()
                        && debt.direction == row.direction()
                        && debt.remaining_cents >= row.amount_cents() => {
                        match bank::possible_manual_match(db, row, debt.id) {
                            Ok(possible_manual_duplicate) => {
                                self.bank_selected.insert(index, BankSelection {
                                    debt_id: debt.id,
                                    possible_manual_duplicate,
                                    allow_manual_duplicate: false,
                                    has_legacy_opening_paid: debt.legacy_paid_cents > 0,
                                    allow_legacy_overlap: false,
                                });
                                self.bank_confirming = false;
                            }
                            Err(error) => self.notice = Some(format!("Cannot check payments: {error}")),
                        }
                    }
                    _ => self.notice = Some("Choose an eligible active debt for this bank row.".into()),
                }
            }
            Message::ClearBankDebt(index) => {
                self.bank_selected.remove(&index);
                self.bank_confirming = false;
            }
            Message::ToggleBankManualOverride(index) => {
                if let Some(selection) = self.bank_selected.get_mut(&index) {
                    if selection.possible_manual_duplicate {
                        selection.allow_manual_duplicate = !selection.allow_manual_duplicate;
                        self.bank_confirming = false;
                    }
                }
            }
            Message::ToggleBankLegacyOverride(index) => {
                if let Some(selection) = self.bank_selected.get_mut(&index) {
                    if selection.has_legacy_opening_paid {
                        selection.allow_legacy_overlap = !selection.allow_legacy_overlap;
                        self.bank_confirming = false;
                    }
                }
            }
            Message::ReviewBankApprovals => {
                if self.bank_selected.is_empty() {
                    self.notice = Some("Select a debt for at least one bank transaction first.".into());
                } else if self.bank_selected.values().any(|entry|
                    entry.possible_manual_duplicate && !entry.allow_manual_duplicate) {
                    self.notice = Some(
                        "Review possible manually recorded duplicates before confirming.".into()
                    );
                } else if self.bank_selected.values().any(|entry|
                    entry.has_legacy_opening_paid && !entry.allow_legacy_overlap) {
                    self.notice = Some(
                        "Check whether these transfers are already part of undated opening repayments.".into()
                    );
                } else {
                    self.bank_confirming = true;
                }
            }
            Message::CancelBankApprovals => self.bank_confirming = false,
            Message::ShowMoreBankRows => {
                if let Some(preview) = &self.bank_preview {
                    self.bank_show_count = self.bank_show_count.saturating_add(40)
                        .min(preview.rows.len());
                }
            },
            Message::ConfirmBankApprovals => {
                if !self.bank_confirming {
                    self.notice = Some("Review your selected bank payments before confirmation.".into());
                } else {
                    let approvals: Vec<bank::Approval> = self.bank_selected.iter()
                        .map(|(&index, selection)| bank::Approval {
                            index,
                            debt_id: selection.debt_id,
                            allow_manual_match: selection.allow_manual_duplicate
                                && selection.possible_manual_duplicate,
                            allow_legacy_overlap: selection.allow_legacy_overlap
                                && selection.has_legacy_opening_paid,
                        }).collect();
                    let result = (|| {
                        let preview = self.bank_preview.as_ref()
                            .ok_or_else(|| "No bank file is being reviewed.".to_owned())?;
                        let db = self.db.as_mut()
                            .ok_or_else(|| "Local database is unavailable.".to_owned())?;
                        let path = self.database_path.as_ref()
                            .ok_or_else(|| "Local database path is unavailable.".to_owned())?;
                        recovery::backup_now(db, path)
                            .map_err(|e| format!("Bank import cancelled: safety backup failed: {e}"))?;
                        bank::commit(db, preview, &approvals)
                    })();
                    self.bank_confirming = false;
                    match result {
                        Ok(imported) => {
                            self.bank_preview = None;
                            self.bank_selected.clear();
                            self.reload();
                            let warning = self.backup_after_change();
                            self.refresh_backups();
                            self.notice = Some(format!(
                                "{imported} bank transaction(s) recorded as repayments.{}",
                                warning.map(|error| format!(" Backup warning: {error}"))
                                    .unwrap_or_default()
                            ));
                        }
                        Err(error) => self.notice = Some(format!(
                            "No bank payments were recorded: {error}"
                        )),
                    }
                }
            }
            Message::BackupNow => {
                let result = (|| {
                    let db = self.db.as_ref().ok_or("Database is unavailable".to_owned())?;
                    let path = self.database_path.as_ref().ok_or("Database path unavailable".to_owned())?;
                    recovery::backup_now(db, path)
                })();
                match result {
                    Ok(path) => {
                        self.refresh_backups();
                        self.notice = Some(format!("Private backup verified and saved: {}", path.display()));
                    }
                    Err(error) => self.notice = Some(format!("Backup failed: {error}")),
                }
            }
            Message::SaveBackupAs => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("debtchaser-backup.sqlite3")
                    .add_filter("SQLite backup", &["sqlite3"])
                    .save_file() {
                    let result = self.db.as_ref().ok_or("Database unavailable".to_owned())
                        .and_then(|db| recovery::manual_backup(db, &path));
                    self.notice = Some(match result {
                        Ok(summary) => format!(
                            "Verified backup saved locally: {} people, {} debts, {} payment records. {}",
                            summary.people, summary.debts, summary.payments, path.display(),
                        ),
                        Err(error) => format!("Backup failed (existing files are never overwritten): {error}"),
                    });
                }
            }
            Message::ChooseRestore => {
                if self.restore_pending {
                    self.notice = Some("A restore is already queued. Cancel it or restart first.".into());
                } else if let Some(path) = rfd::FileDialog::new()
                    .add_filter("SQLite backup", &["sqlite3"])
                    .pick_file() {
                    match recovery::inspect(&path) {
                        Ok(summary) => {
                            self.restore_candidate = Some((path, summary));
                            self.notice = Some("Backup verified. Review the counts and confirm before scheduling any replacement.".into());
                        }
                        Err(error) => {
                            self.restore_candidate = None;
                            self.notice = Some(format!("Restore refused: {error}"));
                        }
                    }
                }
            }
            Message::CancelRestorePreview => {
                self.restore_candidate = None;
                self.notice = Some("Restore preview cancelled. Current data is unchanged.".into());
            }
            Message::StageRestore => {
                if self.restore_pending {
                    self.notice = Some("A restore is already queued; no changes made.".into());
                } else {
                    let result = (|| {
                        let (candidate, _) = self.restore_candidate.as_ref()
                            .ok_or("Choose a backup to restore first".to_owned())?;
                        let db = self.db.as_ref().ok_or("Database unavailable".to_owned())?;
                        let path = self.database_path.as_ref().ok_or("Database path unavailable".to_owned())?;
                        recovery::stage_restore(db, path, candidate)
                    })();
                    match result {
                        Ok((summary, safety)) => {
                            self.restore_candidate = None;
                            self.restore_pending = true;
                            self.refresh_backups();
                            self.notice = Some(format!(
                                "Restore queued: {} people, {} debts, {} payments. \
                                 Close and reopen DebtChaser to apply it. Editing is now locked. \
                                 Pre-restore backup: {}",
                                summary.people, summary.debts, summary.payments, safety.display(),
                            ));
                        }
                        Err(error) => self.notice = Some(format!("Restore was not queued: {error}")),
                    }
                }
            }
            Message::CancelPendingRestore => {
                let result = self.database_path.as_ref()
                    .ok_or("Database path unavailable".to_owned())
                    .and_then(|path| recovery::cancel_pending(path));
                match result {
                    Ok(()) => {
                        self.restore_pending = false;
                        self.restore_candidate = None;
                        self.notice = Some("Queued restore cancelled. Your existing database remains active and editing is unlocked.".into());
                    }
                    Err(error) => self.notice = Some(format!("Cannot cancel restore: {error}")),
                }
            }

        }
    }

    fn export_csv(&mut self, debts: bool) {
        let filename = if debts { "debtchaser-debts.csv" } else { "debtchaser-payments.csv" };
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(filename)
            .add_filter("CSV file", &["csv"])
            .save_file() {
            let result: Result<(), String> = (|| {
                let db = self.db.as_ref().ok_or("Database is unavailable".to_owned())?;
                let bytes = if debts { export::debts_csv(db)? } else { export::payments_csv(db)? };
                export::save(&path, &bytes)
            })();
            self.notice = Some(match result {
                Ok(()) => "CSV export saved locally.".into(),
                Err(error) => format!("CSV export failed: {error}"),
            });
        }
    }

    fn nav_button(&self, label: &'static str, page: Page) -> Element<'_, Message> {
        button(label)
            .on_press(Message::Navigate(page))
            .style(move |theme, status| {
                if self.page == page { button::primary(theme, status) }
                else { button::subtle(theme, status) }
            })
            .width(Length::Fill)
            .padding(12)
            .into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let content = column![
            text("DebtChaser").size(26),
            text("PRIVATE FINANCIAL LEDGER").size(11),
            text(""),
            self.nav_button("Overview", Page::Overview),
            self.nav_button("People", Page::People),
            self.nav_button("Debts & installments", Page::Debts),
            self.nav_button("Transactions", Page::Transactions),
            self.nav_button("Import / Export", Page::ImportExport),
            self.nav_button("Backups & recovery", Page::Backups),
            text(""),
            button(if self.dark { "Light appearance" } else { "Dark appearance" })
                .on_press(Message::ToggleTheme)
                .style(button::secondary)
                .width(Length::Fill),
            text("Offline  •  EUR").size(12),
        ].spacing(10).width(Length::Fill);
        container(content).width(220).height(Length::Fill)
            .padding(20).style(container::rounded_box).into()
    }

    fn view(&self) -> Element<'_, Message> {
        let (heading, subtitle) = match self.page {
            Page::Overview => ("Overview", "Your debts and repayments, at a glance."),
            Page::People => ("People", "Manage everyone you lend to or borrow from."),
            Page::Debts => ("Debts", "Every obligation, installment, and outstanding amount."),
            Page::Transactions => ("Transactions", "Every payment, correction and reversal."),
            Page::ImportExport => ("Import / Export", "Migrate your old workbook or save local CSV copies."),
            Page::Backups => ("Backups & recovery", "Offline snapshots, history and guarded database restoration."),
        };
        let top = row![
            column![text(heading).size(28), text(subtitle).size(14)].spacing(4)
                .width(Length::Fill),
            button("Refresh").on_press(Message::Refresh).style(button::secondary),
        ].spacing(12);
        let content = match self.page {
            Page::Overview => self.overview(),
            Page::People => self.people_screen(),
            Page::Debts => self.debts_screen(),
            Page::Transactions => self.transactions_screen(),
            Page::ImportExport => self.import_export_screen(),
            Page::Backups => self.backup_screen(),
        };
        let mut main = column![top].spacing(16).width(Length::Fill).height(Length::Fill);
        if let Some(notice) = &self.notice {
            main = main.push(row![
                container(text(notice.as_str()).size(13))
                    .padding(12).style(container::rounded_box).width(Length::Fill),
                button("Dismiss").on_press(Message::DismissNotice)
                    .style(button::secondary),
            ].spacing(8));
        }
        if self.restore_pending {
            main = main.push(container(
                text("RESTORE QUEUED — Financial editing is locked. Restart the app to restore, or cancel the queued restore in Backups & recovery.").size(13)
            ).padding(12).style(container::rounded_box).width(Length::Fill));
        }
        main = main.push(scrollable(content).height(Length::Fill));
        row![
            self.sidebar(),
            container(main).width(Length::Fill).height(Length::Fill).padding(22),
        ].spacing(12).height(Length::Fill).into()
    }

    fn metric(title: &'static str, value: i64, description: &'static str) -> Element<'static, Message> {
        container(column![
            text(title).size(14),
            text(locale::euro(value)).size(27),
            text(description).size(12),
        ].spacing(8)).style(container::rounded_box).padding(20)
            .width(Length::FillPortion(1)).into()
    }

    fn overview(&self) -> Element<'_, Message> {
        let owe = &self.summary.i_owe;
        let receive = &self.summary.owed_to_me;
        let mut list = column![
            text("Recent debts").size(20),
            text("Entries appear here as soon as you create them.").size(13),
        ].spacing(12);
        for debt in self.debts.iter().take(7) {
            list = list.push(row![
                text(debt.person_name.as_str()).width(Length::FillPortion(2)),
                text(if debt.direction == Direction::IOwe { "I owe" } else { "Owed to me" })
                    .width(Length::FillPortion(1)),
                text(locale::euro(debt.remaining_cents)).width(Length::FillPortion(2)),
            ].spacing(8));
        }
        if self.debts.is_empty() {
            list = list.push(text("No debts yet. Add a person, then create your first debt."));
        }
        column![
            row![
                Self::metric("I still owe", owe.remaining_cents, "Open payable balance"),
                Self::metric("Others owe me", receive.remaining_cents, "Open receivable balance"),
            ].spacing(16),
            row![
                Self::metric("I have repaid", owe.paid_cents, "Lifetime repayments"),
                Self::metric("I have received", receive.paid_cents, "Lifetime collections"),
            ].spacing(16),
            container(list).style(container::rounded_box).padding(20).width(Length::Fill),
            button("Manage debts").on_press(Message::Navigate(Page::Debts)),
        ].spacing(16).width(Length::Fill).into()
    }

    fn people_screen(&self) -> Element<'_, Message> {
        let editor = container(column![
            text("Add a person").size(20),
            text("Use a name or nickname. No personal data is ever uploaded.").size(12),
            row![
                text_input("Name", &self.person_draft)
                    .on_input(Message::PersonDraft)
                    .on_submit(Message::SavePerson)
                    .padding(10)
                    .width(Length::Fill),
                button("Add person").on_press(Message::SavePerson).style(button::primary)
                    .padding(11),
            ].spacing(10),
        ].spacing(12)).padding(18).width(Length::Fill).style(container::rounded_box);

        let query = self.people_search.trim().to_lowercase();
        let mut list = column![
            row![
                text("Your people").size(20).width(Length::Fill),
                button(if self.show_archived { "Hide archived" } else { "Show archived" })
                    .on_press(Message::ToggleArchived).style(button::secondary),
            ].spacing(12),
            text_input("Search people...", &self.people_search)
                .on_input(Message::PersonSearch).padding(10),
        ].spacing(12);
        let mut count = 0;
        for person in self.people.iter().filter(|p| {
            (self.show_archived || !p.archived)
                && p.name.to_lowercase().contains(query.as_str())
        }) {
            count += 1;
            let action = if person.archived { "Restore" } else { "Archive" };
            list = list.push(container(row![
                column![
                    text(person.name.as_str()).size(16),
                    text(if person.archived { "Archived" } else { "Active" }).size(12),
                ].spacing(2).width(Length::Fill),
                button("Edit").on_press(Message::StartPersonEdit(person.id))
                    .style(button::secondary),
                button(action)
                    .on_press(Message::SetPersonArchived(person.id, !person.archived))
                    .style(button::secondary),
            ].spacing(14)).padding(13).style(container::rounded_box).width(Length::Fill));
        }
        if count == 0 {
            list = list.push(text("No matching people. Add one using the form above."));
        }
        let mut content = column![editor].spacing(16).width(Length::Fill);
        if self.editing_person.is_some() {
            content = content.push(self.person_edit_form());
        }
        content.push(list).into()
    }

    fn sort_label(&self, label: &'static str, field: DebtSort) -> String {
        if self.sort == field {
            format!("{} {}", label, if matches!(self.sort_order, SortOrder::Asc) {
                "↑"
            } else {
                "↓"
            })
        } else {
            label.to_owned()
        }
    }

    fn debts_screen(&self) -> Element<'_, Message> {
        let mut list = column![
            row![
                text_input("Search names or descriptions...", &self.debts_search)
                    .on_input(Message::DebtSearch).padding(10)
                    .width(Length::Fill),
                button(if self.show_archived { "Hide archived" } else { "Show archived" })
                    .on_press(Message::ToggleArchived).style(button::secondary),
            ].spacing(8),
            row![
                text("Sort:").size(13),
                button(self.sort_label("Person", DebtSort::Person))
                    .on_press(Message::ChangeSort(DebtSort::Person))
                    .style(button::secondary),
                button(self.sort_label("Date", DebtSort::OpenedOn))
                    .on_press(Message::ChangeSort(DebtSort::OpenedOn))
                    .style(button::secondary),
                button(self.sort_label("Amount", DebtSort::Principal))
                    .on_press(Message::ChangeSort(DebtSort::Principal))
                    .style(button::secondary),
                button(self.sort_label("Remaining", DebtSort::Remaining))
                    .on_press(Message::ChangeSort(DebtSort::Remaining))
                    .style(button::secondary),
            ].spacing(6),
        ].spacing(12);
        if self.debts.is_empty() {
            list = list.push(container(column![
                text("No debts to display").size(20),
                text("Create a person and add a debt using the form on the right."),
            ].spacing(8)).padding(22).style(container::rounded_box));
        }
        for debt in &self.debts {
            let state = if debt.archived { "Archived" }
                else if debt.remaining_cents == 0 { "Paid in full" }
                else { "Outstanding" };
            let mut actions = row![
                button("Edit").on_press(Message::StartDebtEdit(debt.id)).style(button::secondary)
            ].spacing(7);
            if debt.archived {
                actions = actions.push(button("Restore")
                    .on_press(Message::SetDebtArchived(debt.id, false))
                    .style(button::secondary));
            } else if debt.remaining_cents == 0 {
                actions = actions.push(button("Archive")
                    .on_press(Message::SetDebtArchived(debt.id, true))
                    .style(button::secondary));
            } else {
                actions = actions.push(button("Add installment")
                    .on_press(Message::SelectDebt(debt.id))
                    .style(button::secondary));
            }
            list = list.push(container(column![
                row![
                    text(debt.person_name.as_str()).size(18).width(Length::Fill),
                    text(if debt.direction == Direction::IOwe { "I owe" } else { "Owed to me" })
                        .size(12),
                ].spacing(8),
                text(debt.description.as_str()).size(12),
                row![
                    text(format!("Remaining  {}", locale::euro(debt.remaining_cents)))
                        .width(Length::Fill),
                    text(format!("of {}", locale::euro(debt.principal_cents)))
                        .size(13),
                ].spacing(8),
                row![
                    text(format!("{}  ·  {}", if debt.opened_on_known {
                        locale::german_date(&debt.opened_on)
                    } else { "Date not recorded".into() }, state))
                        .size(12).width(Length::Fill),
                    actions,
                ],
            ].spacing(8)).padding(16).style(container::rounded_box).width(Length::Fill));
        }

        let mut editor = column![].spacing(16).width(Length::FillPortion(2));
        if self.editing_debt.is_some() {
            editor = editor.push(self.debt_edit_form());
        }
        editor = editor.push(self.payment_form()).push(self.debt_form());
        row![
            list.width(Length::FillPortion(3)),
            editor,
        ].spacing(16).width(Length::Fill).into()
    }

    fn debt_form(&self) -> Element<'_, Message> {
        let choices: Vec<PersonChoice> = self.people.iter().filter(|p| !p.archived)
            .map(|p| PersonChoice { id: p.id, name: p.name.clone() }).collect();
        let person_select: Element<'_, Message> = if choices.is_empty() {
            text("Add an active person first.").into()
        } else {
            pick_list(choices, self.selected_person.clone(), Message::ChoosePerson)
                .width(Length::Fill).into()
        };
        let content = column![
            text("New debt").size(20),
            text("Person").size(13),
            person_select,
            row![
                button("I owe")
                     .style(|theme, status| {
                        if self.direction == Direction::IOwe { button::primary(theme, status) }
                        else { button::secondary(theme, status) }
                    })
                    .on_press(Message::ChooseDirection(Direction::IOwe)),
                button("Owed to me")
                     .style(|theme, status| {
                        if self.direction == Direction::OwedToMe { button::primary(theme, status) }
                        else { button::secondary(theme, status) }
                    })
                    .on_press(Message::ChooseDirection(Direction::OwedToMe)),
            ].spacing(8),
            text("Original amount (EUR)").size(13),
            text_input("1.234,56", &self.debt_amount)
                .on_input(Message::DebtAmount).padding(10),
            text("Opening date").size(13),
            text_input("DD.MM.YYYY", &self.debt_date)
                .on_input(Message::DebtDate).padding(10),
            text("Description (optional)").size(13),
            text_input("What was this for?", &self.debt_description)
                .on_input(Message::DebtDescription).padding(10),
            button("Create debt").on_press(Message::SaveDebt)
                .style(button::primary).padding(11).width(Length::Fill),
        ].spacing(9);
        container(content).padding(18).style(container::rounded_box)
            .width(Length::Fill).into()
    }

    fn payment_form(&self) -> Element<'_, Message> {
        let Some(debt) = self.selected_debt
            .and_then(|id| self.debts.iter().find(|d| d.id == id)) else {
            return container(column![
                text("Record installment").size(20),
                text("Choose 'Add installment' on an outstanding debt to record a payment."),
            ].spacing(10)).padding(18).style(container::rounded_box).width(Length::Fill).into();
        };
        let choices = vec![
            PaymentMethod::Sparkasse,
            PaymentMethod::Revolut,
            PaymentMethod::Cash,
            PaymentMethod::Other,
        ];
        container(column![
            text("Record installment").size(20),
            text(format!("{}  ·  {}", debt.person_name, locale::euro(debt.remaining_cents)))
                .size(13),
            text("Payment amount (EUR)").size(13),
            text_input("0,00", &self.payment_amount)
                .on_input(Message::PaymentAmount).padding(10),
            text("Payment date").size(13),
            text_input("DD.MM.YYYY", &self.payment_date)
                .on_input(Message::PaymentDate).padding(10),
            text("Payment method").size(13),
            pick_list(choices, Some(self.payment_method), Message::ChoosePaymentMethod)
                .width(Length::Fill),
            text("Notes (optional)").size(13),
            text_input("Reference or comment", &self.payment_notes)
                .on_input(Message::PaymentNotes).padding(10),
            button("Save installment").on_press(Message::SavePayment)
                .style(button::primary).width(Length::Fill).padding(11),
        ].spacing(9)).padding(18).style(container::rounded_box)
            .width(Length::Fill).into()
    }
    fn person_edit_form(&self) -> Element<'_, Message> {
        container(column![
            text("Edit person").size(20),
            text("Name").size(13),
            text_input("Name", &self.person_edit_name)
                .on_input(Message::PersonEditName).padding(10),
            text("Notes").size(13),
            text_input("Optional notes", &self.person_edit_notes)
                .on_input(Message::PersonEditNotes).padding(10),
            row![
                button("Cancel").on_press(Message::CancelPersonEdit).style(button::secondary),
                button("Save changes").on_press(Message::SavePersonEdit).style(button::primary),
            ].spacing(8),
        ].spacing(10)).padding(18).style(container::rounded_box)
            .width(Length::Fill).into()
    }

    fn debt_edit_form(&self) -> Element<'_, Message> {
        container(column![
            text("Edit debt").size(20),
            text("Original amount (EUR)").size(13),
            text_input("1.234,56", &self.debt_edit_amount)
                .on_input(Message::DebtEditAmount).padding(10),
            text("Opening date (leave blank if never recorded in the old workbook)").size(13),
            text_input("DD.MM.YYYY", &self.debt_edit_date)
                .on_input(Message::DebtEditDate).padding(10),
            text("Description").size(13),
            text_input("What was this for?", &self.debt_edit_description)
                .on_input(Message::DebtEditDescription).padding(10),
            text("The original amount cannot be less than the sum already paid.").size(12),
            row![
                button("Cancel").on_press(Message::CancelDebtEdit).style(button::secondary),
                button("Save changes").on_press(Message::SaveDebtEdit).style(button::primary),
            ].spacing(8),
        ].spacing(10)).padding(18).style(container::rounded_box)
            .width(Length::Fill).into()
    }

    fn transactions_screen(&self) -> Element<'_, Message> {
        let search = self.history_search.trim().to_lowercase();
        let mut content = column![
            row![
                text_input("Search people, methods, dates, or notes...", &self.history_search)
                    .on_input(Message::HistorySearch).padding(10)
                    .width(Length::Fill),
                button(if self.show_reversed { "Hide reversed" } else { "Show reversed" })
                    .on_press(Message::ToggleReversed).style(button::secondary),
            ].spacing(10),
            text("Newest payment dates first · All amounts in EUR").size(12),
        ].spacing(12).width(Length::Fill);
        if self.correcting_payment.is_some() {
            content = content.push(self.correction_form());
        }
        if self.pending_reversal.is_some() {
            content = content.push(self.reversal_form());
        }
        let mut visible = 0;
        for payment in self.payments.iter().filter(|payment| {
            (self.show_reversed || payment.reversed_at.is_none()) &&
            (search.is_empty() || format!(
                "{} {} {} {} {} {}",
                payment.person_name,
                PaymentMethod::from(payment.method),
                payment.paid_on,
                locale::german_date(&payment.paid_on),
                payment.notes,
                payment.amount_cents,
            ).to_lowercase().contains(search.as_str()))
        }) {
            visible += 1;
            let status = if payment.reversed_at.is_some() { "Reversed" } else { "Active" };
            let mut card = column![
                row![
                    text(payment.person_name.as_str()).size(18).width(Length::Fill),
                    text(locale::euro(payment.amount_cents)).size(19),
                ].spacing(10),
                row![
                    text(if payment.direction == Direction::IOwe {
                        "I repaid"
                    } else { "I received" }).size(12),
                    text(format!("{} · {}", locale::german_date(&payment.paid_on),
                        PaymentMethod::from(payment.method))).size(12),
                    text(status).size(12),
                ].spacing(14),
            ].spacing(8);
            if !payment.notes.is_empty() {
                card = card.push(text(payment.notes.as_str()).size(13));
            }
            if let Some(replaces_id) = payment.replaces_payment_id {
                card = card.push(text(format!("Corrected installment #{}", replaces_id)).size(12));
            }
            if payment.reversed_at.is_some() {
                card = card.push(text(format!("Reason: {}", payment.reversal_reason)).size(12));
            } else {
                card = card.push(row![
                    button("Correct").on_press(Message::StartCorrection(payment.id))
                        .style(button::secondary),
                    button("Reverse").on_press(Message::RequestReversal(payment.id))
                        .style(button::secondary),
                ].spacing(8));
            }
            content = content.push(
                container(card).padding(16).style(container::rounded_box).width(Length::Fill)
            );
        }
        if visible == 0 {
            content = content.push(container(column![
                text("No transactions found").size(20),
                text("Payments appear here after you record installments."),
            ].spacing(8)).style(container::rounded_box).padding(20));
        }
        content.into()
    }

    fn correction_form(&self) -> Element<'_, Message> {
        let choices = vec![
            PaymentMethod::Sparkasse,
            PaymentMethod::Revolut,
            PaymentMethod::Cash,
            PaymentMethod::Other,
        ];
        container(column![
            text("Correct installment").size(20),
            text("The original remains in history, marked reversed. A replacement is created atomically.")
                .size(12),
            text("Correct amount (EUR)").size(13),
            text_input("1.234,56", &self.correction_amount)
                .on_input(Message::CorrectionAmount).padding(10),
            text("Payment date").size(13),
            text_input("DD.MM.YYYY", &self.correction_date)
                .on_input(Message::CorrectionDate).padding(10),
            text("Payment method").size(13),
            pick_list(choices, Some(self.correction_method), Message::CorrectionMethod)
                .width(Length::Fill),
            text("Notes").size(13),
            text_input("Optional transaction notes", &self.correction_notes)
                .on_input(Message::CorrectionNotes).padding(10),
            text("Reason for correction (required)").size(13),
            text_input("e.g. entered the wrong amount", &self.correction_reason)
                .on_input(Message::CorrectionReason).padding(10),
            row![
                button("Cancel").on_press(Message::CancelCorrection).style(button::secondary),
                button("Save correction").on_press(Message::SaveCorrection).style(button::primary),
            ].spacing(8),
        ].spacing(9)).padding(20).style(container::rounded_box)
            .width(Length::Fill).into()
    }

    fn reversal_form(&self) -> Element<'_, Message> {
        container(column![
            text("Reverse this installment?").size(20),
            text("This changes the outstanding debt balance. The transaction remains in the audit history.")
                .size(12),
            text("Reason (required)").size(13),
            text_input("e.g. transfer was entered twice", &self.reversal_reason)
                .on_input(Message::ReversalReason).padding(10),
            row![
                button("Cancel").on_press(Message::CancelReversal).style(button::secondary),
                button("Confirm reversal").on_press(Message::ConfirmReversal).style(button::primary),
            ].spacing(8),
        ].spacing(9)).padding(20).style(container::rounded_box)
            .width(Length::Fill).into()
    }

    fn import_export_screen(&self) -> Element<'_, Message> {
        let intro = container(column![
            text("Move your old spreadsheet into DebtChaser").size(21),
            text("Supports the seven-sheet DebtChaser OnlyOffice/Excel workbook. All processing is local.").size(13),
            text("1. Choose workbook   2. Review totals and dated payments   3. Confirm import").size(13),
            text("Older undated repayments stay as opening balances, not invented transactions.").size(12),
            button("Choose .xlsx / .ods workbook")
                .on_press(Message::LoadLegacy).style(button::primary).padding(12),
        ].spacing(10)).padding(18).style(container::rounded_box)
            .width(Length::Fill);

        let mut content = column![intro].spacing(18).width(Length::Fill);

        if let Some(preview) = &self.import_preview {
            let debt_sum = preview.debts.iter().map(|d| d.principal)
                .try_fold(0i64, |sum, n| sum.checked_add(n));
            let amount = debt_sum.map(locale::euro).unwrap_or_else(|| "Overflow".into());
            let mut review = column![
                text("Import preview — nothing saved yet").size(20),
                text(format!("{} debts · {} dated payments · original amounts: {}",
                    preview.debts.len(), preview.payments.len(), amount)),
                text(format!("{} consistency warning(s)", preview.warnings.len())).size(13),
            ].spacing(10);
            if preview.warnings.is_empty() {
                review = review.push(text("Balances reconcile. Review each imported entry below before confirming.").size(13));
            } else {
                review = review.push(text("Import is blocked until every warning is resolved. No rows will be imported.").size(13));
                for warning in preview.warnings.iter().take(12) {
                    review = review.push(text(warning.as_str()).size(12));
                }
                if preview.warnings.len() > 12 {
                    review = review.push(text(format!("{} more warnings not shown.",
                        preview.warnings.len() - 12)).size(12));
                }
            }
            review = review.push(text("Debts and opening balances").size(17));
            for debt in &preview.debts {
                review = review.push(container(column![
                    row![
                        text(debt.person.as_str()).width(Length::Fill),
                        text(if debt.direction == Direction::IOwe {
                            "I owe"
                        } else { "Owed to me" }).size(12),
                    ].spacing(10),
                    text(format!("Original: {}  ·  Prior undated: {}",
                        locale::euro(debt.principal), locale::euro(debt.opening_paid))).size(13),
                ].spacing(4)).padding(10).style(container::rounded_box).width(Length::Fill));
            }
            review = review.push(text("Dated installment transactions").size(17));
            if preview.payments.is_empty() {
                review = review.push(text("No dated payments found. Older undated totals are preserved separately.").size(13));
            }
            for payment in &preview.payments {
                review = review.push(container(row![
                    text(payment.person.as_str()).width(Length::Fill),
                    text(locale::german_date(&payment.date)).size(12),
                    text(locale::euro(payment.amount)).size(13),
                ].spacing(10)).padding(10).style(container::rounded_box).width(Length::Fill));
            }
            let mut confirmation = button("Import these reviewed records")
                .style(button::primary).padding(12);
            if preview.warnings.is_empty() {
                confirmation = confirmation.on_press(Message::ConfirmLegacy);
            }
            review = review.push(row![
                button("Discard preview").on_press(Message::DiscardLegacy)
                    .style(button::secondary).padding(12),
                confirmation,
            ].spacing(10));
            content = content.push(container(review).padding(18)
                .style(container::rounded_box).width(Length::Fill));
        }
        content = content.push(self.bank_import_screen());
        let exports = container(column![
            text("Export a local backup copy").size(21),
            text("German CSV: semicolon-separated, UTF-8 BOM, exact decimal cents.").size(13),
            text("Exported files contain personal financial data. Keep them out of your public GitHub repository.").size(12),
            row![
                button("Export debts CSV").on_press(Message::ExportDebts)
                    .style(button::secondary).padding(12),
                button("Export transactions CSV").on_press(Message::ExportPayments)
                    .style(button::secondary).padding(12),
            ].spacing(10),
            text("CSV exports are for inspection or data transfer; they are not a full SQLite backup.").size(12),
        ].spacing(10)).padding(18).style(container::rounded_box)
            .width(Length::Fill);
        content.push(exports).into()
    }

    fn bank_import_screen(&self) -> Element<'_, Message> {
        let header = container(column![
            text("Sparkasse: review bank transactions").size(21),
            text("Local CSV-CAMT export only. Ordinary bank spending is never classified as a debt payment automatically.").size(13),
            text("1. Open a CSV file   2. Choose a debt for each intended installment   3. Review and confirm").size(13),
            text("Suggestions are not selections. Duplicate or unbooked rows cannot be approved.").size(12),
            button("Choose Sparkasse CSV-CAMT")
                .on_press(Message::LoadBank).style(button::primary).padding(12),
        ].spacing(10)).padding(18).style(container::rounded_box)
            .width(Length::Fill);
        let mut content = column![header].spacing(12).width(Length::Fill);
        let Some(preview) = &self.bank_preview else {
            return content.into();
        };
        let selectable = preview.rows.iter().filter(|row| row.selectable()).count();
        let duplicates = preview.rows.iter().filter(|row| row.duplicate != bank::Duplicate::No).count();
        content = content.push(
            container(column![
                text(format!("Bank preview: {}", preview.filename)).size(20),
                text(format!(
                    "{} transactions · {} eligible · {} duplicate row(s) · {} currently selected",
                    preview.rows.len(), selectable, duplicates, self.bank_selected.len()
                )).size(13),
                text("Only selections you approve are considered for import. All other bank transactions are ignored.").size(12),
                button("Discard this bank preview").on_press(Message::DiscardBank)
                    .style(button::secondary),
            ].spacing(8)).style(container::rounded_box).padding(14).width(Length::Fill)
        );
        for warning in preview.warnings.iter().take(12) {
            content = content.push(text(warning.as_str()).size(12));
        }
        if preview.warnings.len() > 12 {
            content = content.push(text(format!(
                "{} additional parsing warnings.", preview.warnings.len() - 12,
            )).size(12));
        }
        for row in preview.rows.iter().take(self.bank_show_count) {
            let index = row.index;
            let direction = if row.direction() == Direction::IOwe {
                "Outgoing → payment of what I owe"
            } else {
                "Incoming → repayment received"
            };
            let mut card = column![
                row![
                    text(if row.counterparty.is_empty() { "Unknown counterparty" }
                        else { row.counterparty.as_str() }).size(17).width(Length::Fill),
                    text(locale::euro(row.signed_cents)).size(17),
                ].spacing(10),
                text(format!("{} · {}", locale::german_date(&row.booking_date), direction)).size(12),
            ].spacing(7);
            if !row.purpose.is_empty() {
                card = card.push(text(row.purpose.as_str()).size(13));
            }
            if !row.booking_type.is_empty() {
                card = card.push(text(format!("Booking type: {}", row.booking_type)).size(12));
            }
            match row.duplicate {
                bank::Duplicate::AlreadyImported => {
                    card = card.push(text("Already imported — blocked.").size(12));
                }
                bank::Duplicate::RepeatedInFile => {
                    card = card.push(text("Duplicate row in this bank file — blocked.").size(12));
                }
                bank::Duplicate::No => {
                    if !row.booked {
                        card = card.push(text("Not confirmed as booked / EUR — blocked.").size(12));
                    }
                }
            }
            if row.selectable() {
                if let Some(id) = row.suggested_debt {
                    if let Some(debt) = self.bank_debts.iter().find(|debt| debt.id == id) {
                        card = card.push(text(format!(
                            "Possible match: {} — {} remaining. You must still choose it.",
                            debt.person_name, locale::euro(debt.remaining_cents),
                        )).size(12));
                    }
                }
                let choices: Vec<BankDebtChoice> = self.bank_debts.iter()
                    .filter(|debt| !debt.archived
                        && debt.direction == row.direction()
                        && debt.remaining_cents >= row.amount_cents())
                    .map(|debt| BankDebtChoice {
                        id: debt.id,
                        label: format!("{} · {} remaining · #{}",
                            debt.person_name, locale::euro(debt.remaining_cents), debt.id),
                    }).collect();
                let selected = self.bank_selected.get(&index);
                let current = selected.and_then(|selected|
                    choices.iter().find(|choice| choice.id == selected.debt_id).cloned()
                );
                if choices.is_empty() {
                    card = card.push(text(
                        "No eligible debt fits this payment. Create or update a debt first."
                    ).size(12));
                } else {
                    card = card.push(row![
                        pick_list(choices, current, move |choice|
                            Message::ChooseBankDebt(index, choice))
                            .width(Length::Fill),
                        button("Skip").on_press(Message::ClearBankDebt(index))
                            .style(button::secondary),
                    ].spacing(9));
                }
                if let Some(selected) = selected {
                    if selected.possible_manual_duplicate {
                        card = card.push(text(
                            "Possible duplicate: this debt already has a payment of the same amount on this date."
                        ).size(12));
                        card = card.push(button(
                            if selected.allow_manual_duplicate {
                                "Acknowledged: keep both payments"
                            } else {
                                "I reviewed this: allow an additional payment"
                            }
                        ).on_press(Message::ToggleBankManualOverride(index))
                            .style(button::secondary));
                    } else {
                        card = card.push(text("Selected for final review — not yet imported.").size(12));
                    }
                    if selected.has_legacy_opening_paid {
                        card = card.push(text(
                            "Important: this debt has older repayments without recorded dates. This bank transfer might already be included in that opening total."
                        ).size(12));
                        card = card.push(button(
                            if selected.allow_legacy_overlap {
                                "Acknowledged: not included in the opening total"
                            } else {
                                "I checked: this payment is NOT in the opening total"
                            }
                        ).on_press(Message::ToggleBankLegacyOverride(index))
                            .style(button::secondary));
                    }
                }
            }
            content = content.push(container(card).padding(15)
                .style(container::rounded_box).width(Length::Fill));
        }
        if self.bank_show_count < preview.rows.len() {
            content = content.push(button(format!(
                "Show next 40 bank rows ({} remaining)",
                preview.rows.len() - self.bank_show_count,
            )).on_press(Message::ShowMoreBankRows).style(button::secondary));
        }
        let count = self.bank_selected.len();
        let mut outgoing: i64 = 0;
        let mut incoming: i64 = 0;
        let mut overflow = false;
        for row in &preview.rows {
            if self.bank_selected.contains_key(&row.index) {
                let current = if row.direction() == Direction::IOwe {
                    &mut outgoing
                } else {
                    &mut incoming
                };
                if let Some(new_value) = current.checked_add(row.amount_cents()) {
                    *current = new_value;
                } else {
                    overflow = true;
                }
            }
        }
        content = content.push(container(column![
            text("Confirm selected installments").size(19),
            text(format!(
                "{} manually selected · {} outgoing · {} incoming",
                count, locale::euro(outgoing), locale::euro(incoming)
            )).size(13),
            text("Your selection is not final until you confirm below.").size(12),
            if self.bank_confirming {
                let mut confirm = button("Confirm and record selected payments")
                    .style(button::primary).padding(12);
                if count > 0 && !overflow {
                    confirm = confirm.on_press(Message::ConfirmBankApprovals);
                }
                row![
                    button("Back to review").on_press(Message::CancelBankApprovals)
                        .style(button::secondary),
                    confirm,
                ].spacing(10)
            } else {
                row![
                    button("Review selected payments")
                        .on_press(Message::ReviewBankApprovals)
                        .style(button::primary)
                        .padding(12),
                ]
            },
            text("A duplicate or overpayment found during saving rejects the whole batch.").size(12),
        ].spacing(10)).padding(18).style(container::rounded_box).width(Length::Fill));
        content.into()
    }

    fn backup_screen(&self) -> Element<'_, Message> {
        let location = self.database_path.as_ref()
            .and_then(|path| path.parent())
            .map(|dir| dir.join("backups").display().to_string())
            .unwrap_or_else(|| "Windows AppData directory unavailable".into());
        let mut content = column![
            container(column![
                text("Keep your records recoverable").size(21),
                text("DebtChaser creates a consistent SQLite snapshot on startup or after saved changes, at most once every 24 hours.").size(13),
                text("Up to 10 automatic snapshots are retained. User-made and pre-restore safety copies are not rotated.").size(12),
                text("Backups are local SQLite files, not encrypted archives. Keep this folder private.").size(12),
                text(format!("Private backup folder: {location}")).size(12),
                row![
                    button("Back up now")
                        .on_press(Message::BackupNow).style(button::primary).padding(11),
                    button("Save a backup as...")
                        .on_press(Message::SaveBackupAs).style(button::secondary).padding(11),
                ].spacing(10),
            ].spacing(10)).padding(18).style(container::rounded_box)
                .width(Length::Fill),
        ].spacing(16).width(Length::Fill);

        let mut records = column![
            text(format!("Available private snapshots ({})", self.backups.len())).size(19),
        ].spacing(10);
        if self.backups.is_empty() {
            records = records.push(
                text("No local snapshots yet. Save your first manual backup above.").size(13)
            );
        }
        for item in self.backups.iter().take(30) {
            records = records.push(container(row![
                text(item.name.as_str()).width(Length::Fill),
                text(format!("{} KB", (item.size_bytes + 1023) / 1024)).size(12),
            ].spacing(12)).padding(10).style(container::rounded_box).width(Length::Fill));
        }
        if self.backups.len() > 30 {
            records = records.push(text("Showing 30 most recent files. Older backups remain in the private folder.").size(12));
        }
        content = content.push(
            container(records).padding(18).style(container::rounded_box).width(Length::Fill)
        );

        let mut restore = column![
            text("Restore a previous database").size(21),
            text("Restoring replaces all current debt records, people and transactions with those in the selected backup.").size(13),
            text("For safety, DebtChaser validates the selected file and saves your current database before scheduling the replacement.").size(12),
            text("The replacement is applied only the next time DebtChaser starts, after closing the active database.").size(12),
        ].spacing(10);

        if self.restore_pending {
            restore = restore.push(text(
                "RESTORE QUEUED: financial editing is locked. Close and reopen DebtChaser to apply the selected backup."
            ).size(13));
            restore = restore.push(
                button("Cancel queued restore and continue editing")
                    .on_press(Message::CancelPendingRestore)
                    .style(button::secondary).padding(11)
            );
        } else {
            restore = restore.push(
                button("Choose a database backup...")
                    .on_press(Message::ChooseRestore)
                    .style(button::secondary).padding(11)
            );
            if let Some((path, summary)) = &self.restore_candidate {
                restore = restore.push(
                    container(column![
                        text("Backup verified — final review").size(18),
                        text(format!("File: {}", path.display())).size(12),
                        text(format!("{} people · {} debts · {} payment entries",
                            summary.people, summary.debts, summary.payments)).size(14),
                        text(format!("Database schema version: {}", summary.schema_version)).size(12),
                        text("Any changes made after this backup will be absent from the restored database. Your current state is saved separately before the swap.").size(12),
                        row![
                            button("Cancel").on_press(Message::CancelRestorePreview)
                                .style(button::secondary),
                            button("Schedule restore and lock editing")
                                .on_press(Message::StageRestore)
                                .style(button::primary),
                        ].spacing(8),
                    ].spacing(9)).padding(14).style(container::rounded_box)
                        .width(Length::Fill)
                );
            }
        }
        content.push(container(restore).padding(18)
            .style(container::rounded_box).width(Length::Fill)).into()
    }

}
