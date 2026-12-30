//! Match an immutable manuscript snapshot to its authorized citation keys.
//! The caller supplies project lookup and verifies the snapshot at export.
use super::{Preview, Rendering, Result, comparison, label, message, prepare, reading::Reading};
use reference_domain::ReferenceId;
use reference_word::protocol::Work;
use reference_word_docx::draft::{Draft, Syntax};
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
};

pub(crate) struct Manuscript<'a> {
    pub(crate) path: &'a Path,
    pub(crate) syntax: &'a Syntax,
    pub(crate) keys: &'a [String],
    pub(crate) ids: &'a [ReferenceId],
    pub(crate) aliases: HashMap<String, String>,
}

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Resolution {
    pub(crate) works: HashMap<String, Work>,
    pub(crate) conflicts: BTreeSet<String>,
    pub(crate) requested: BTreeSet<String>,
    pub(crate) journal_notes: BTreeSet<String>,
}

impl Manuscript<'_> {
    pub(crate) fn inspect(
        self,
        rendering: Rendering<'_>,
        resolve: impl FnOnce(&BTreeSet<String>) -> Result<Resolution>,
        current: impl Fn(&Resolution) -> bool + Send + Sync + 'static,
    ) -> Result<Preview> {
        let (draft, paragraphs) = Draft::preview_with(self.path, self.syntax).map_err(message)?;
        let keys = draft
            .sites()
            .iter()
            .flat_map(|s| s.keys.iter().cloned())
            .collect::<BTreeSet<_>>();
        let resolved = resolve(&keys)?;
        let works = &resolved.works;
        let ids = self
            .keys
            .iter()
            .zip(self.ids)
            .filter(|(k, _)| {
                keys.contains(*k) && works.contains_key(self.aliases.get(*k).unwrap_or(k))
            })
            .map(|(k, id)| (k.as_str(), *id))
            .collect::<HashMap<_, _>>();
        let missing = keys
            .iter()
            .filter(|k| !ids.contains_key(k.as_str()))
            .collect::<Vec<_>>();
        let unused = self
            .keys
            .iter()
            .filter(|k| !keys.contains(*k))
            .collect::<Vec<_>>();
        let mut summary = format!(
            "{} {}    {} {}",
            label("unknown"),
            missing.len(),
            label("unused"),
            unused.len()
        );
        let unused_names = list(self.syntax, &unused)?;
        let issues = paragraphs.iter().map(|p| p.issues.len()).sum::<usize>();
        if issues > 0 {
            summary.push_str(&format!("    {} {issues}", label("marker-error")));
        }
        if !resolved.conflicts.is_empty() {
            let conflicts = resolved.conflicts.iter().collect::<Vec<_>>();
            summary.push_str(&format!(
                "\n{}  {}",
                label("doi-conflict"),
                list(self.syntax, &conflicts)?
            ));
        }
        for note in &resolved.journal_notes {
            summary.push('\n');
            summary.push_str(note);
        }
        if keys.is_empty() || !missing.is_empty() || issues > 0 {
            let mut after = if issues > 0 && missing.is_empty() {
                label("marker-help").to_owned()
            } else if keys.is_empty() {
                label("draft-empty").to_owned()
            } else {
                format!(
                    "{}\n{}\n\n{}",
                    label("unknown"),
                    list(self.syntax, &missing)?,
                    label("resolve-help")
                )
            };
            if !unused.is_empty() {
                after.push_str(&format!("\n\n{}\n{unused_names}", label("unused")));
            }
            return Ok(Preview {
                reading: Some(Reading::new(paragraphs, draft.sites(), &ids, None)),
                before: comparison(draft.sites().iter().map(|s| s.text.clone()), String::new()),
                after,
                counts: (draft.sites().len(), works.len()),
                report: summary,
                allowed: vec![],
                doc: None,
                original: Some(draft.proof()),
                layout: None,
                recovery: None,
                draft: true,
            });
        }
        let sites = draft.sites().to_vec();
        let original = draft.proof();
        let doc = draft
            .bind_with_aliases(works, &self.aliases)
            .map_err(message)?
            .with_publish_guard(move || current(&resolved));
        let mut preview = prepare(doc, rendering, true)?;
        if preview.layout.is_none() {
            preview.original = Some(original);
        }
        preview.reading = Some(Reading::new(
            paragraphs,
            &sites,
            &ids,
            preview.layout.as_ref().map(|layout| &layout.rendered),
        ));
        let mut lines = vec![summary];
        if !unused_names.is_empty() {
            lines.push(unused_names);
        }
        lines.push(preview.report);
        preview.report = lines.join("\n");
        Ok(preview)
    }
}

fn list(syntax: &Syntax, keys: &[&String]) -> Result<String> {
    let mut names = keys
        .iter()
        .take(50)
        .map(|&s| {
            syntax
                .format(std::slice::from_ref(s), None)
                .map_err(message)
        })
        .collect::<Result<Vec<_>>>()?;
    if names.len() < keys.len() {
        names.push("...".to_owned());
    }
    Ok(names.join("  "))
}
