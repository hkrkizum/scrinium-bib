//! Identify the exact journal and separator slots of each supported layout.

use super::options::{Layout, Options, unsupported};
use super::patch::{Changes, suppress};
use crate::{BUILTINS, Result};
use roxmltree::{Document, Node};
use std::sync::OnceLock;

pub(super) fn metadata<'a, 'i>(root: Node<'a, 'i>) -> Result<Node<'a, 'i>> {
    root.first_element_child()
        .filter(|n| n.has_tag_name("info"))
        .ok_or_else(unsupported)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Template {
    Nlm,
    Apa,
    Ama,
    Nature,
    Sist,
    Elsevier,
}

impl Template {
    pub(super) fn root(self) -> Result<Node<'static, 'static>> {
        static STYLES: [OnceLock<Option<Document<'static>>>; 6] = [const { OnceLock::new() }; 6];
        let index = self as usize;
        STYLES[index]
            .get_or_init(|| Document::parse(BUILTINS[index]).ok())
            .as_ref()
            .map(Document::root_element)
            .ok_or_else(unsupported)
    }

    pub(super) fn identify(root: Node<'_, '_>) -> Result<Self> {
        // This is only a candidate selector. The caller subsequently verifies
        // every byte of the reconstructed formatting section.
        let has = |name| {
            root.children()
                .any(|n| n.has_tag_name("macro") && n.attribute("name") == Some(name))
        };
        let candidate = if has("source-serial") {
            Self::Apa
        } else if has("label-collection-number") {
            Self::Nlm
        } else if has("label-chapter-number") {
            Self::Ama
        } else if has("issuance") {
            Self::Nature
        } else if has("locators") {
            Self::Sist
        } else if has("year-date") {
            Self::Elsevier
        } else {
            return Err(unsupported());
        };
        let original = candidate.root()?;
        let fixed = |name: &str| !matches!(name, "default-locale" | "page-range-format");
        if [root, original]
            .into_iter()
            .zip([original, root])
            .any(|(a, b)| {
                a.attributes().any(|attr| {
                    fixed(attr.name()) && b.attribute(attr.name()) != Some(attr.value())
                })
            })
        {
            return Err(unsupported());
        }
        Ok(candidate)
    }

    fn journal<'a, 'i>(self, root: Node<'a, 'i>) -> Result<Node<'a, 'i>> {
        root.descendants()
            .find(|n| {
                if !n.has_tag_name("text") || n.attribute("variable") != Some("container-title") {
                    return false;
                }
                match self {
                    Self::Apa => n
                        .ancestors()
                        .any(|p| p.attribute("name") == Some("source-serial")),
                    Self::Ama => n
                        .prev_sibling_element()
                        .is_some_and(|p| p.attribute("macro") == Some("editor")),
                    Self::Elsevier => n
                        .prev_sibling_element()
                        .is_some_and(|p| p.attribute("variable") == Some("title")),
                    Self::Nlm | Self::Nature | Self::Sist => n.ancestors().any(|p| {
                        p.attribute("type")
                            .is_some_and(|v| v.split_whitespace().any(|t| t == "article-journal"))
                    }),
                }
            })
            .ok_or_else(unsupported)
    }

    // CSL layout delimiter applies between citations. Bibliographies
    // instead place their main field separator inside a group or a suffix.
    fn separator<'a, 'i>(self, root: Node<'a, 'i>) -> Result<(Node<'a, 'i>, &'static str)> {
        let node = if self == Self::Sist {
            self.journal(root)?
        } else {
            let key = if self == Self::Apa {
                "author-and-contributors"
            } else {
                "author"
            };
            root.descendants()
                .find(|n| {
                    n.has_tag_name("text")
                        && n.attribute("macro") == Some(key)
                        && n.ancestors().any(|p| {
                            p.has_tag_name("bibliography")
                                || p.attribute("name") == Some("bibliography")
                        })
                })
                .ok_or_else(unsupported)?
        };
        if self == Self::Elsevier {
            return Ok((node, "suffix"));
        }
        let group = node
            .parent_element()
            .filter(|p| p.has_tag_name("group"))
            .ok_or_else(unsupported)?;
        Ok((group, "delimiter"))
    }

    pub(super) fn read(self, root: Node<'_, '_>) -> Result<Options> {
        let (target, key) = self.separator(root)?;
        let mut bibliography = read_layout(root, "bibliography", true)?;
        bibliography.delimiter = target.attribute(key).unwrap_or_default().into();
        let prints = |variable| {
            root.descendants()
                .any(|n| n.has_tag_name("text") && n.attribute("variable") == Some(variable))
        };
        Ok(Options {
            citation: read_layout(root, "citation", self == Self::Apa)?,
            bibliography,
            journal_short: self.journal(root)?.attribute("form") == Some("short"),
            doi: (self != Self::Sist).then(|| prints("DOI")),
            url: Some(prints("URL")),
            page_range: root
                .attribute("page-range-format")
                .unwrap_or_default()
                .into(),
        })
    }

    pub(super) fn body(self, options: &Options) -> Result<String> {
        let root = self.root()?;
        let mut changes = Changes::default();
        for (kind, layout) in [
            ("citation", &options.citation),
            ("bibliography", &options.bibliography),
        ] {
            let block = child(root, kind)?;
            let node = child(block, "layout")?;
            changes.attribute(node, "prefix", &layout.prefix);
            changes.attribute(node, "suffix", &layout.suffix);
            changes.attribute(
                node,
                "vertical-align",
                if layout.superscript { "sup" } else { "" },
            );
            if kind == "citation" {
                changes.attribute(node, "delimiter", &layout.delimiter);
            } else {
                let (target, key) = self.separator(root)?;
                changes.attribute(target, key, &layout.delimiter);
            }
            if layout.authors {
                let base = read_layout(root, kind, true)?;
                for (name, n) in [
                    ("et-al-min", layout.et_al_min),
                    ("et-al-use-first", layout.et_al_use_first),
                ] {
                    changes.attribute(
                        block,
                        name,
                        &if n == 0 { String::new() } else { n.to_string() },
                    );
                }
                // APA uses an ellipsis and the last author by default.
                // A user-specified count means exactly that many initial names.
                if layout.et_al_min != base.et_al_min
                    || layout.et_al_use_first != base.et_al_use_first
                {
                    changes.attribute(block, "et-al-use-last", "");
                }
            }
        }
        let journal = self.journal(root)?;
        changes.attribute(
            journal,
            "form",
            if options.journal_short { "short" } else { "" },
        );
        if !options.journal_short {
            changes.attribute(journal, "strip-periods", "");
        }
        let mut xml = changes.finish(root.document().input_text())?;
        if options.doi == Some(false) {
            xml = suppress(&xml, "DOI")?;
        }
        if options.url == Some(false) {
            xml = suppress(&xml, "URL")?;
        }
        // None of the editable slots above is in the root or metadata.
        let end = metadata(root)?.range().end;
        let tail = root.document().input_text().len() - root.range().end;
        Ok(xml[end..xml.len() - tail].into())
    }
}

fn child<'a, 'i>(parent: Node<'a, 'i>, name: &str) -> Result<Node<'a, 'i>> {
    parent
        .children()
        .find(|n| n.has_tag_name(name))
        .ok_or_else(unsupported)
}

fn read_layout(root: Node<'_, '_>, kind: &str, authors: bool) -> Result<Layout> {
    let block = child(root, kind)?;
    let node = child(block, "layout")?;
    let attr = |name| node.attribute(name).unwrap_or_default().to_owned();
    let count = |name| {
        block
            .attribute(name)
            .unwrap_or("0")
            .parse::<u32>()
            .map_err(|_| unsupported())
    };
    Ok(Layout {
        prefix: attr("prefix"),
        suffix: attr("suffix"),
        delimiter: attr("delimiter"),
        superscript: node.attribute("vertical-align") == Some("sup"),
        authors,
        et_al_min: count("et-al-min")?,
        et_al_use_first: count("et-al-use-first")?,
    })
}
