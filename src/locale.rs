//! Presentation-only money/date conversions. Persist integer cents and ISO dates.
use crate::ledger;

pub fn euro_cents(value: &str) -> Result<i64, &'static str> {
    let value = value.trim().strip_suffix('€').unwrap_or(value.trim()).trim();
    let mut parts = value.split(',');
    let whole = parts.next().unwrap_or("");
    let cents = parts.next();
    if parts.next().is_some() || whole.is_empty() {
        return Err("Use an amount like 1.234,56");
    }
    let valid_whole = if whole.contains('.') {
        let groups: Vec<_> = whole.split('.').collect();
        !groups.is_empty()
            && (1..=3).contains(&groups[0].len())
            && groups[0].bytes().all(|c| c.is_ascii_digit())
            && groups[1..].iter().all(|group| {
                group.len() == 3 && group.bytes().all(|c| c.is_ascii_digit())
            })
    } else {
        whole.bytes().all(|c| c.is_ascii_digit())
    };
    if !valid_whole {
        return Err("Use German number formatting: 1.234,56");
    }
    let whole_number: i64 = whole.replace('.', "").parse().map_err(|_| "Amount is too large")?;
    let decimals: i64 = match cents {
        None => 0,
        Some(c) if c.len() == 1 && c.bytes().all(|b| b.is_ascii_digit()) => {
            (c.as_bytes()[0] - b'0') as i64 * 10
        }
        Some(c) if c.len() == 2 && c.bytes().all(|b| b.is_ascii_digit()) => {
            c.parse().map_err(|_| "Invalid cents")?
        }
        _ => return Err("Use at most two decimal places after the comma"),
    };
    let amount = whole_number.checked_mul(100)
        .and_then(|n| n.checked_add(decimals))
        .ok_or("Amount is too large")?;
    if amount <= 0 { return Err("Amount must be greater than zero"); }
    Ok(amount)
}

pub fn euro(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let absolute = cents.unsigned_abs();
    let digits = (absolute / 100).to_string();
    let mut grouped = String::new();
    for (index, ch) in digits.chars().rev().enumerate() {
        if index != 0 && index % 3 == 0 { grouped.push('.'); }
        grouped.push(ch);
    }
    let whole: String = grouped.chars().rev().collect();
    format!("{sign}{whole},{:02} €", absolute % 100)
}

/// Enter 05.01.2026, store 2026-01-05. Bad dates are rejected by ledger.
pub fn iso_date(value: &str) -> Result<String, &'static str> {
    let fields: Vec<_> = value.trim().split('.').collect();
    if fields.len() != 3 || fields[0].len() != 2 || fields[1].len() != 2
        || fields[2].len() != 4 || !fields.iter().all(|x| x.bytes().all(|b| b.is_ascii_digit())) {
        return Err("Enter the date as DD.MM.YYYY");
    }
    let iso = format!("{}-{}-{}", fields[2], fields[1], fields[0]);
    ledger::check_date(&iso).map_err(|_| "That calendar date is invalid")?;
    Ok(iso)
}

pub fn german_date(iso: &str) -> String {
    let fields: Vec<_> = iso.split('-').collect();
    if fields.len() != 3 { return iso.to_owned(); }
    format!("{}.{}.{}", fields[2], fields[1], fields[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts_are_exact() {
        assert_eq!(euro_cents("1.234,56").unwrap(), 123_456);
        assert_eq!(euro_cents("5,5 €").unwrap(), 550);
        assert!(euro_cents("1.23,00").is_err());
        assert!(euro_cents("1,234").is_err());
        assert!(euro_cents("-2,00").is_err());
        assert!(euro_cents("0,00").is_err());
        assert_eq!(euro(123_456), "1.234,56 €");
        assert_eq!(euro(0), "0,00 €");
    }
    #[test]
    fn german_date_is_validated() {
        assert_eq!(iso_date("29.02.2024").unwrap(), "2024-02-29");
        assert!(iso_date("29.02.2025").is_err());
        assert!(iso_date("2026-01-01").is_err());
        assert_eq!(german_date("2026-01-05"), "05.01.2026");
    }
}
