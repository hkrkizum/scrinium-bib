//! Decode the visible input values in one pass, leaving the active settings intact.

use crate::config::{Preferences, absolute};
use reference_application::naming::{valid_key_template, valid_pdf_template};
use std::{path::Path, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    General,
    Backup,
    Alerts,
    Files,
    Display,
    Transfer,
}

#[derive(Debug)]
pub(super) struct Issue {
    pub(super) page: Page,
    pub(super) message: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Field {
    Root,
    Recent,
    Backup,
    Idle,
    Daily,
    Weekly,
    Monthly,
    Bulk,
    Days,
    Count,
    Size,
    Delay,
    Key,
    Pdf,
    Font,
    Row,
}

pub(super) fn values(prefs: &Preferences) -> [(Field, String); 16] {
    let app = &prefs.app;
    let backup = &app.backup;
    [
        (Field::Root, app.default_directory.display().to_string()),
        (Field::Recent, app.recent_limit.to_string()),
        (Field::Backup, backup.directory.display().to_string()),
        (Field::Idle, backup.idle_minutes.to_string()),
        (Field::Daily, backup.daily.to_string()),
        (Field::Weekly, backup.weekly.to_string()),
        (Field::Monthly, backup.monthly.to_string()),
        (Field::Bulk, backup.bulk_import_threshold.to_string()),
        (Field::Days, backup.days_since_full_backup.to_string()),
        (Field::Count, backup.unprotected_pdf_count.to_string()),
        (Field::Size, backup.unprotected_size_mb.to_string()),
        (Field::Delay, app.import_threshold_seconds.to_string()),
        (Field::Key, prefs.library.key_template.clone()),
        (Field::Pdf, prefs.library.pdf_template.clone()),
        (Field::Font, app.font_size.to_string()),
        (Field::Row, app.row_height.to_string()),
    ]
}

fn number<T: FromStr + Ord>(value: &str, minimum: T, maximum: T) -> Option<T> {
    let value = value.trim().parse::<T>().ok()?;
    (minimum..=maximum).contains(&value).then_some(value)
}

pub(super) fn font_size(text: &str) -> Option<u16> {
    number(text, 12, 20)
}

pub(super) fn apply(
    base: &Preferences,
    inputs: impl IntoIterator<Item = (Field, String)>,
) -> Result<Preferences, Issue> {
    use self::Field::*;
    let mut prefs = base.clone();
    let app = &mut prefs.app;
    let backup = &mut app.backup;
    for (field, text) in inputs {
        let invalid = |page, message| Issue { page, message };
        match field {
            Root => {
                if !absolute(Path::new(&text)) {
                    return Err(invalid(Page::General, "prefs-root-error"));
                }
                app.default_directory = text.into();
            }
            Recent => {
                app.recent_limit =
                    number(&text, 1, 50).ok_or(invalid(Page::General, "prefs-recent-error"))?
            }
            Backup => {
                if !text.is_empty() && !absolute(Path::new(&text)) {
                    return Err(invalid(Page::Backup, "prefs-backup-error"));
                }
                backup.directory = text.into();
            }
            Idle => {
                backup.idle_minutes =
                    number(&text, 1, 1440).ok_or(invalid(Page::Backup, "prefs-idle-error"))?
            }
            Daily => {
                backup.daily =
                    number(&text, 1, 90).ok_or(invalid(Page::Backup, "prefs-daily-error"))?
            }
            Weekly => {
                backup.weekly =
                    number(&text, 0, 52).ok_or(invalid(Page::Backup, "prefs-weekly-error"))?
            }
            Monthly => {
                backup.monthly =
                    number(&text, 0, 120).ok_or(invalid(Page::Backup, "prefs-monthly-error"))?
            }
            Bulk => {
                backup.bulk_import_threshold =
                    number(&text, 1, 1_000_000).ok_or(invalid(Page::Backup, "prefs-bulk-error"))?
            }
            Days => {
                backup.days_since_full_backup =
                    number(&text, 1, 3650).ok_or(invalid(Page::Alerts, "prefs-days-error"))?
            }
            Count => {
                backup.unprotected_pdf_count =
                    number(&text, 1, 1_000_000).ok_or(invalid(Page::Alerts, "prefs-count-error"))?
            }
            Size => {
                backup.unprotected_size_mb =
                    number(&text, 1, 1_000_000).ok_or(invalid(Page::Alerts, "prefs-size-error"))?
            }
            Delay => {
                app.import_threshold_seconds =
                    number(&text, 0, 3600).ok_or(invalid(Page::Alerts, "prefs-delay-error"))?
            }
            Key => {
                if !valid_key_template(&text) {
                    return Err(invalid(Page::Files, "prefs-key-error"));
                }
                prefs.library.key_template = text;
            }
            Pdf => {
                if !valid_pdf_template(&text) {
                    return Err(invalid(Page::Files, "prefs-pdf-error"));
                }
                prefs.library.pdf_template = text;
            }
            Font => {
                app.font_size =
                    font_size(&text).ok_or(invalid(Page::Display, "prefs-font-error"))?
            }
            Row => {
                app.row_height =
                    number(&text, 24, 56).ok_or(invalid(Page::Display, "prefs-row-error"))?
            }
        }
    }
    Ok(prefs)
}

pub(super) fn replace(current: &Preferences, mut replacement: Preferences) -> Preferences {
    replacement.library.inherit_data(current.library.clone());
    replacement
}

// Use a synthetic example regardless of the currently selected reference.
pub(super) fn preview(key: &str, pdf: &str) -> Option<(String, String)> {
    use reference_application::naming::{key_stem, pdf_name};
    use reference_domain::{
        Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind,
    };
    let bibliography = Bibliography {
        kind: ReferenceKind::JournalArticle,
        title: "Memory and learning".into(),
        authors: vec![Author::Person {
            family: "Smith".into(),
            given: "A".into(),
        }],
        year: Some(2024),
        container_title: Some("Journal".into()),
        doi: Some("10.1000/example".into()),
        pmid: Some("12345".into()),
        abstract_text: None,
        metadata: Vec::new(),
    };
    let key = key_stem(key, &bibliography)?;
    let reference = Reference {
        id: ReferenceId(1),
        citation_key: CitationKey::new(&key)?,
        bibliography,
    };
    Some((key, pdf_name(pdf, &reference, "article.pdf")?))
}
