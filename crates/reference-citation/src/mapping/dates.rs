//! Accept verified single dates only. NBIB uses month names for DP and compact digits for DEP.
use hayagriva::types::Date;

use super::fields::Fields;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Parse a single bibliographic date, including common PubMed formats.
pub(crate) fn parse(value: &str) -> Option<Date> {
    let year = value.get(..4)?;
    if !year.bytes().all(|b| b.is_ascii_digit()) || year == "0000" {
        return None;
    }
    let text = if value.len() == 8 && value.bytes().all(|b| b.is_ascii_digit()) {
        format!("{year}-{}-{}", &value[4..6], &value[6..])
    } else if value.as_bytes().get(4).is_some_and(u8::is_ascii_whitespace) {
        let mut parts = value[4..].split_whitespace();
        let name = parts.next()?;
        let month = MONTHS
            .iter()
            .position(|m| m.eq_ignore_ascii_case(name) || m[..3].eq_ignore_ascii_case(name))?
            + 1;
        match (parts.next(), parts.next()) {
            (Some(day), None) => format!("{year}-{month:02}-{day}"),
            (None, None) => format!("{year}-{month:02}"),
            _ => return None,
        }
    } else if value.contains('/') && value.contains('-') {
        // Mixed separators can represent a period such as 2024-04/05.
        return None;
    } else {
        value.replace('/', "-")
    };
    text.parse().ok()
}

/// Precedence for work-level publication dates.
pub(crate) const ISSUE_DATES: [&str; 3] = ["print-date", "publication-date", "epub-date"];

pub(super) fn issued(
    fields: &Fields<'_>,
    warn: &mut impl FnMut(&str),
) -> Option<(Date, Option<&'static str>)> {
    let year = fields.0.year.filter(|year| (1..=9999).contains(year));
    let mut date = None;
    for key in ISSUE_DATES {
        if key == "epub-date" && year.is_some() {
            break;
        }
        for text in fields.values(key) {
            let Some(candidate) = parse(text) else {
                warn("Invalid publication date");
                continue;
            };
            if key == "publication-date" && year.is_some_and(|y| y != candidate.year) {
                warn("Invalid publication date");
                continue;
            }
            match date {
                None => date = Some(candidate),
                Some(current)
                    if current.year == candidate.year
                        && current.month.is_none_or(|m| candidate.month == Some(m))
                        && current.day.is_none() =>
                {
                    date = Some(candidate)
                }
                Some(_) => {}
            }
        }
        if let Some(date) = date {
            return Some((date, Some(key)));
        }
    }
    year.map(|year| (Date::from_year(year), None))
}
