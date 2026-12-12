mod storage;
mod ledger;
mod catalog;
mod dashboard;
mod locale;
mod ui;

fn main() -> iced::Result {
    ui::run()
}
