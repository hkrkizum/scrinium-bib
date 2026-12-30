//! Do not turn hidden text into a visible citation or bibliography entry.
//! When styles conflict, keep the conservative answer instead of simulating
//! Word's toggle precedence or guessing which compatibility style it chose.
use super::{W, kind};
use crate::{
    model::{Error, Result},
    package::{self, Parts},
};
use roxmltree::{Node, NodeId};
use std::collections::{HashMap, HashSet};

const MAX_LINKS: usize = 32_768;

fn hides(n: Node<'_, '_>) -> bool {
    matches!(kind(n), "vanish" | "webHidden" | "specVanish")
        && !matches!(n.attribute((W, "val")), Some("false" | "off" | "0"))
}

#[derive(Default)]
pub(super) struct Visibility {
    names: HashSet<String>,
    text_default: bool,
    table_default: bool,
}

impl Visibility {
    pub(super) fn read(parts: &Parts) -> Result<Self> {
        let mut hidden = Self::default();
        let mut count = 0;
        for path in parts.keys().filter(|p| super::word_xml(p)) {
            let text = package::text(parts, path)?;
            if !text.contains("styles") {
                continue;
            }
            let doc = package::parse(text)?;
            let root = doc.root_element();
            if kind(root) != "styles" {
                continue;
            }
            let mut children = HashMap::<&str, Vec<&str>>::new();
            let mut defaults = vec![];
            let mut pending = vec![];
            for style in root.children().filter(Node::is_element) {
                if kind(style) == "docDefaults" {
                    hidden.text_default |= style.descendants().any(hides);
                    continue;
                }
                if kind(style) != "style" {
                    continue;
                }
                let Some(name) = style.attribute((W, "styleId")) else {
                    if style.descendants().any(hides) {
                        return Err(Error::Unsupported);
                    }
                    continue;
                };
                count += 1;
                if count > MAX_LINKS || name.len() > 512 {
                    return Err(Error::TooLarge);
                }
                if style.descendants().any(hides) {
                    pending.push(name);
                }
                if style
                    .attribute((W, "default"))
                    .is_some_and(|v| !matches!(v, "0" | "false" | "off"))
                {
                    defaults.push((name, style.attribute((W, "type")) == Some("table")));
                }
                for parent in style
                    .children()
                    .filter(|&n| kind(n) == "basedOn")
                    .filter_map(|n| n.attribute((W, "val")))
                {
                    count += 1;
                    if count > MAX_LINKS {
                        return Err(Error::TooLarge);
                    }
                    children.entry(parent).or_default().push(name);
                }
            }
            // Walk each inheritance edge at most once. A cycle never
            // recurses, and a long chain isn't repeated per citation.
            while let Some(name) = pending.pop() {
                hidden.names.insert(name.into());
                if let Some(derived) = children.remove(name) {
                    pending.extend(derived);
                }
            }
            for (id, table) in defaults {
                if hidden.names.contains(id) {
                    if table {
                        hidden.table_default = true;
                    } else {
                        hidden.text_default = true;
                    }
                }
            }
        }
        Ok(hidden)
    }

    pub(super) fn owners(&self, nodes: &[Node<'_, '_>]) -> HashSet<NodeId> {
        let mut owners = HashSet::new();
        for &n in nodes {
            let hidden = match kind(n) {
                "tbl" if self.table_default => {
                    owners.insert(n.id());
                    continue;
                }
                "rStyle" | "pStyle" | "tblStyle" => n
                    .attribute((W, "val"))
                    .is_some_and(|name| self.names.contains(name)),
                _ => hides(n),
            };
            if hidden && let Some(owner) = n.parent_element().and_then(|p| p.parent_element()) {
                owners.insert(owner.id());
            }
        }
        owners
    }

    pub(super) fn unsafe_text(&self, node: Node<'_, '_>, owners: &HashSet<NodeId>) -> bool {
        self.text_default
            || (!owners.is_empty() && node.ancestors().any(|a| owners.contains(&a.id())))
    }
}

// Only renderer input is scrubbed. Word copies keep the original run properties.
pub(crate) fn mask_concealed(parts: &mut Parts) -> Result<()> {
    let styles = Visibility::read(parts)?;
    for (name, bytes) in parts {
        if !super::word_xml(name) {
            continue;
        }
        let text = std::str::from_utf8(bytes).map_err(|_| Error::Unsupported)?;
        let tree = package::parse(text)?;
        let nodes = tree
            .descendants()
            .filter(|n| n.is_element())
            .collect::<Vec<_>>();
        let owners = styles.owners(&nodes);
        let mut clean = String::new();
        let mut start = 0;
        for node in nodes {
            if kind(node) == "t" && node.range().start >= start && styles.unsafe_text(node, &owners)
            {
                clean.push_str(&text[start..node.range().start]);
                start = node.range().end;
            }
        }
        if start != 0 {
            clean.push_str(&text[start..]);
            *bytes = clean.into_bytes().into();
        }
    }
    Ok(())
}
