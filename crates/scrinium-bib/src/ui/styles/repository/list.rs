//! Merge installed styles with public metadata by canonical CSL ID.
use reference_citation::{
    catalog::{Catalog, StyleInfo},
    public::Repository,
};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    All,
    Installed,
    Updates,
    Selected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Builtin,
    Local,
    Installed,
    Update,
    Available,
}

impl Kind {
    pub(super) fn selectable(self) -> bool {
        matches!(self, Self::Installed | Self::Update | Self::Available)
    }
}

pub(super) struct List {
    pub(super) catalog: Catalog,
    installed: HashMap<String, usize>,
    pub(super) remote: Option<Repository>,
    pub(super) picks: BTreeSet<String>,
}

impl List {
    pub(super) fn new(catalog: Catalog) -> Self {
        let installed = catalog
            .styles()
            .iter()
            .enumerate()
            .map(|(index, info)| (info.id.clone(), index))
            .collect();
        Self {
            installed,
            catalog,
            remote: None,
            picks: BTreeSet::new(),
        }
    }

    pub(super) fn replace(&mut self, remote: Repository) -> usize {
        let count = self.picks.len();
        self.picks.retain(|id| remote.get(id).is_some());
        self.remote = Some(remote);
        count - self.picks.len()
    }

    pub(super) fn installed(&self, id: &str) -> Option<&StyleInfo> {
        self.catalog.styles().get(*self.installed.get(id)?)
    }

    pub(super) fn kind(&self, id: &str) -> Kind {
        match (
            self.installed(id),
            self.remote.as_ref().and_then(|repo| repo.get(id)),
        ) {
            (Some(info), _) if info.builtin => Kind::Builtin,
            (Some(info), Some(entry)) if entry.newer_than(info) => Kind::Update,
            (Some(_), Some(_)) => Kind::Installed,
            (None, Some(_)) => Kind::Available,
            (_, None) => Kind::Local,
        }
    }

    pub(super) fn search(&self, query: &str, scope: Scope) -> Vec<String> {
        let selected = |id: &str| scope != Scope::Selected || self.picks.contains(id);
        let mut rows = Vec::new();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        for info in self.catalog.styles() {
            let id = &info.id;
            if !selected(id) || (scope == Scope::Updates && self.kind(id) != Kind::Update) {
                continue;
            }
            let remote = self.remote.as_ref().and_then(|repo| repo.get(id));
            if terms
                .iter()
                .all(|term| info.matches(term) || remote.is_some_and(|entry| entry.matches(term)))
            {
                rows.push(id.clone());
            }
        }
        if matches!(scope, Scope::All | Scope::Selected)
            && let Some(repo) = &self.remote
        {
            rows.extend(
                repo.search(query)
                    .into_iter()
                    .filter(|entry| !self.installed.contains_key(&entry.id) && selected(&entry.id))
                    .map(|entry| entry.id.clone()),
            );
        }
        rows
    }

    pub(super) fn toggle(&mut self, id: &str) -> bool {
        self.kind(id).selectable() && (self.picks.remove(id) || self.picks.insert(id.to_owned()))
    }
}
