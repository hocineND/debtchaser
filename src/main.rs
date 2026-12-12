mod storage;
mod ledger;
mod catalog;
mod dashboard;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = storage::default_database_path()?;
    let conn = storage::open(&path)?;
    println!("DebtChaser database initialized at {}", path.display());
    drop(conn);
    Ok(())
}
