//! Compatibility with the explicit year-suffix nodes in the bundled APA style.

use crate::{
    BUILTINS, Result, Warning, editor, layout,
    mapping::{self, Mapping},
};
use hayagriva::citationberg::IndependentStyle;
use hayagriva::types::FormatString;
use hayagriva::{Entry, Rendered};
use reference_domain::{Reference, ReferenceId};
use std::collections::HashMap;
use std::ops::Range;

use crate::engine::{mismatch, parse};

struct Template {
    xml: String,
    body: Range<usize>,
    layouts: layout::Layouts,
}

fn verified(xml: &str) -> Option<Template> {
    if xml == BUILTINS[1] {
        return Some(Template {
            xml: xml.to_owned(),
            body: 0..xml.len(),
            layouts: layout::Layouts::new(),
        });
    }
    // Both the generated branch and the underlying style have to match
    // exactly. External styles and hand-edited macros are never rewritten.
    let (base, layouts) = layout::split(xml).ok()?;
    let mut body = editor::personal_apa_body(&base)?;
    let tail = base.len() - body.end;
    let xml = layout::wrap(base, &layouts, true).ok()?;
    body.end = xml.len() - tail;
    Some(Template { xml, body, layouts })
}

// Hayagriva 0.10 runs three disambiguation passes, which can leave the fourth
// author/year set unresolved. It also stores suffix indices in a u8. Check the
// actual bibliography order and retry only for sets missing the right suffix.
pub(super) fn complete_apa(
    xml: &str,
    entries: &mut HashMap<ReferenceId, Entry>,
    sources: &HashMap<ReferenceId, &Reference>,
    rendered: &Rendered,
    warnings: &mut Vec<Warning>,
) -> Result<Option<IndependentStyle>> {
    const TAG: &str = r#"<text variable="year-suffix"/>"#;
    if entries.len() < 2 {
        return Ok(None);
    }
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
    if !groups.values().any(|g| g.len() > 1) {
        return Ok(None);
    }
    let template = verified(xml);
    let mut missing = Vec::new();
    for ((_, year), group) in groups {
        if group.len() < 2 {
            continue;
        }
        let mut custom = false;
        for (id, _) in &group {
            let source = sources.get(id).ok_or_else(mismatch)?;
            let kind = match mapping::classification(source.bibliography.kind) {
                Mapping::Direct(kind) | Mapping::Approximate(kind) => kind,
                Mapping::Unsupported => "document",
            };
            let layout = template.as_ref().and_then(|s| s.layouts.get(kind));
            custom |= layout.is_some();
            if template.is_none()
                || layout.is_some_and(|slots| !slots.iter().any(|s| s.field == "issued"))
            {
                warnings.push(Warning {
                    id: *id,
                    message: "Check author-year disambiguation".into(),
                });
            }
        }
        if custom
            || group.iter().enumerate().any(|(i, (_, item))| {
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
    let Some(Template { xml, body, .. }) = template else {
        return Ok(None);
    };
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
    let replacement = xml[body.clone()].replace(TAG, &addition);
    let mut retry = xml;
    retry.replace_range(body, &replacement);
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
