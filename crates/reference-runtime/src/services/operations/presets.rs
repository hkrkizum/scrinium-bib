//! Named import profiles, saved searches and library views.
//! Edits and view activation compare both the definition and its stable identity.
mod changes;
#[cfg(test)]
mod tests;

pub use self::changes::Edit;
use crate::{
    config::{self, Filters, ImportProfile, LibraryConfig, SavedList, SavedView},
    contracts::{Query, Scope},
    services::papers,
};
use reference_domain::Label;
use reference_import::Format;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

type Entries<T> = BTreeMap<String, T>;

/// Bind each kind of named setting to its own definitions, identities and validation.
pub struct Collection<T> {
    entries: fn(&mut LibraryConfig) -> &mut Entries<T>,
    identities: Option<fn(&mut LibraryConfig) -> &mut Entries<String>>,
    validate: fn(&T) -> Result<(), &'static str>,
}

/// Reusable import options. The source file and preview decisions are excluded.
pub const PROFILES: Collection<ImportProfile> = Collection {
    entries: |cfg| &mut cfg.profiles,
    identities: None,
    validate: |value| {
        let (format, root) = fields(value)?;
        profile(format, &value.source, root).map(|_| ())
    },
};

/// Advanced search expressions with stable manuscript source identities.
pub const SEARCHES: Collection<String> = Collection {
    entries: |cfg| &mut cfg.searches,
    identities: Some(|cfg| &mut cfg.search_ids),
    validate: |value| saved_query(value).map(|_| ()),
};

/// Saved filters and column order with stable manuscript source identities.
pub const VIEWS: Collection<SavedView> = Collection {
    entries: |cfg| &mut cfg.views,
    identities: Some(|cfg| &mut cfg.view_ids),
    validate: |view| {
        (view.valid() && view.filters.searchable())
            .then_some(())
            .ok_or("view-invalid")
    },
};

/// The last durable version observed in one library by one caller.
pub struct Snapshot<T> {
    db: PathBuf,
    collection: Collection<T>,
    entries: Entries<T>,
    identities: Entries<String>,
}

impl<T> Collection<T> {
    /// Load only the selected table and its identities.
    pub fn load(self, db: &Path) -> io::Result<Snapshot<T>> {
        let mut cfg = config::library(db)?;
        Ok(Snapshot {
            db: db.to_owned(),
            entries: std::mem::take((self.entries)(&mut cfg)),
            identities: self
                .identities
                .map(|ids| std::mem::take(ids(&mut cfg)))
                .unwrap_or_default(),
            collection: self,
        })
    }
}

impl<T: Eq + Clone> Snapshot<T> {
    /// Current definitions in name order.
    pub fn entries(&self) -> &Entries<T> {
        &self.entries
    }

    /// Commit one edit. Publish the new definitions and identities together only
    /// after the write succeeded. A stale edit leaves the snapshot untouched.
    pub fn edit(&mut self, edit: Edit<'_, T>) -> Result<Option<String>, &'static str> {
        if let Edit::New(_, value) | Edit::Update(_, value) = &edit {
            (self.collection.validate)(value)?;
        }
        let mut failure = "preset-write-error";
        let mut selected = None;
        let mut updated = Entries::new();
        let mut updated_ids = Entries::new();
        config::update_library(&self.db, |settings| {
            let old = match &edit {
                Edit::New(..) => None,
                Edit::Rename(name, _) | Edit::Delete(name) | Edit::Update(name, _) => Some(*name),
            };
            let values = (self.collection.entries)(settings);
            selected = changes::change(values, &self.entries, edit).map_err(|message| {
                failure = message;
                io::Error::other(message)
            })?;
            updated = values.clone();
            if let Some(map) = self.collection.identities {
                let ids = map(settings);
                if let Some(name) = old
                    && ids.get(name) != self.identities.get(name)
                {
                    failure = "preset-stale";
                    return Err(io::Error::other(failure));
                }
                let previous = old.and_then(|name| ids.remove(name));
                if let Some(name) = &selected {
                    let id = match previous {
                        Some(id) => id,
                        None => papers::new_identity()?,
                    };
                    ids.insert(name.clone(), id);
                }
                updated_ids = ids.clone();
            }
            Ok(())
        })
        .map_err(|_| failure)?;
        self.identities = updated_ids;
        self.entries = updated;
        Ok(selected)
    }
}

/// Bind submitted criteria to their label and exclude transient presentation state.
pub fn capture(
    query: &Query,
    labels: &[Label],
    current: SavedList,
) -> Result<SavedView, &'static str> {
    let scope = labels
        .iter()
        .find(|label| query.scope == Scope::Label(label.id));
    Ok(SavedView {
        filters: Filters::capture(query, scope)?,
        columns: current.columns,
    })
}

impl Snapshot<SavedView> {
    /// Resolve the saved scope and merge only its columns into the latest list.
    /// Return the new query only when the list update is durable.
    pub fn open(
        &self,
        name: &str,
        labels: &[Label],
        current: SavedList,
    ) -> Result<(Query, SavedList), &'static str> {
        let view = self.entries.get(name).ok_or("preset-stale")?;
        let query = view.query(labels)?;
        let mut updated = None;
        let mut error = "preset-write-error";
        config::update_library(&self.db, |cfg| {
            if cfg.views.get(name) != Some(view)
                || cfg.view_ids.get(name) != self.identities.get(name)
            {
                error = "preset-stale";
                return Err(io::Error::other(error));
            }
            let list = cfg.list.get_or_insert(current);
            list.columns.clone_from(&view.columns);
            if list.resolved_columns().is_none() {
                error = "view-invalid";
                return Err(io::Error::other(error));
            }
            updated = Some(list.clone());
            Ok(())
        })
        .map_err(|_| error)?;
        Ok((query, updated.ok_or("view-invalid")?))
    }
}

/// Validate local import options before saving a profile.
pub fn profile(format: Format, source: &str, root: &str) -> Result<ImportProfile, &'static str> {
    if source.trim().is_empty()
        || source.trim().chars().count() > 512
        || source.chars().any(char::is_control)
    {
        return Err("profile-source-error");
    }
    let root = PathBuf::from(root.trim());
    if !root.as_os_str().is_empty() && !crate::config::absolute(&root) {
        return Err("profile-root-error");
    }
    let format = match format {
        Format::Nbib => "nbib",
        Format::EndNoteXml => "endnote",
        Format::Ris => "ris",
        Format::BibTex => "bibtex",
    };
    Ok(ImportProfile {
        source: source.trim().into(),
        format: format.into(),
        root,
    })
}

/// Decode a portable profile for an import request.
pub fn fields(profile: &ImportProfile) -> Result<(Format, &str), &'static str> {
    let format = match profile.format.as_str() {
        "nbib" => Format::Nbib,
        "endnote" => Format::EndNoteXml,
        "ris" => Format::Ris,
        "bibtex" => Format::BibTex,
        _ => return Err("profile-invalid"),
    };
    let root = profile.root.to_str().ok_or("profile-root-error")?;
    Ok((format, root))
}

/// Preserve the complete validated expression, including grouping and whitespace.
pub fn saved_query(text: &str) -> Result<String, &'static str> {
    if text.trim().is_empty() || !super::query::valid(text) {
        Err("saved-search-error")
    } else {
        Ok(text.to_owned())
    }
}
