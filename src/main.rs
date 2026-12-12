mod storage;
mod ledger;
mod catalog;
mod dashboard;
mod history;
mod legacy;
mod export;
mod locale;
mod ui;

fn main() -> iced::Result {
    ui::run()
}
