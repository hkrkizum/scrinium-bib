//! Compatibility with the explicit year-suffix nodes in the bundled APA style.

use crate::{BUILTINS, Result, editor};
use hayagriva::citationberg::IndependentStyle;
use hayagriva::types::FormatString;
use hayagriva::{Entry, Rendered};
use reference_domain::ReferenceId;
use std::collections::HashMap;

use crate::engine::{mismatch, parse};

// Hayagriva 0.10 runs three disambiguation passes, which can leave the fourth
// author/year set unresolved. It also stores suffix indices in a u8. Check the
// actual bibliography order and retry only for sets missing the right suffix.
pub(super) fn complete_apa(
    xml: &str,
    entries: &mut HashMap<ReferenceId, Entry>,
    rendered: &Rendered,
) -> Result<Option<IndependentStyle>> {
    const TAG: &str = r#"<text variable="year-suffix"/>"#;
    if entries.len() < 2 || !xml.contains(TAG) {
        return Ok(None);
    }
    let body = if xml == BUILTINS[1] {
        0..xml.len()
    } else if let Some(body) = editor::personal_apa_body(xml) {
        body
    } else {
        return Ok(None);
    };
    let mut groups = HashMap::new();
    for item in &rendered.bibliography.as_ref().ok_or_else(mismatch)?.items {
        let id = ReferenceId(item.key.parse().map_err(|_| mismatch())?);
        let entry = entries.get(&id).ok_or_else(mismatch)?;
        if let (Some(authors), Some(date)) = (entry.authors(), entry.date()) {
            groups
                .entry((authors, date.year))
                .or_insert_with(Vec::new)
                .push((id, item));
        }
    }
    let mut missing = Vec::new();
    for ((_, year), group) in groups {
        if group.len() > 1
            && group.iter().enumerate().any(|(i, (_, item))| {
                !format!("{:#}", item.content).contains(&format!("({year}{}", letters(i)))
            })
        {
            missing.extend(
                group
                    .into_iter()
                    .enumerate()
                    .map(|(i, (id, _))| (id, letters(i))),
            );
        }
    }
    if missing.is_empty() {
        return Ok(None);
    }
    // Only the template can introduce CSL variables. User titles and affixes
    // may contain the words "call-number" without using this temporary slot.
    if BUILTINS[1].contains("call-number") {
        return Err(mismatch());
    }
    for (id, suffix) in missing {
        let entry = entries.get_mut(&id).ok_or_else(mismatch)?;
        entry.set_call_number(FormatString::with_value(suffix));
    }
    let addition = format!(r#"{TAG}<text variable="call-number"/>"#);
    let mut retry = xml.to_owned();
    retry.replace_range(body.clone(), &xml[body].replace(TAG, &addition));
    parse(&retry).map(Some)
}

fn letters(mut n: usize) -> String {
    let mut result = String::new();
    loop {
        result.insert(0, char::from(b'a' + (n % 26) as u8));
        if n < 26 {
            return result;
        }
        n = n / 26 - 1;
    }
}
