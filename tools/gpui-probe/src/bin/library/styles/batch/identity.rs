//! Bind on an explicit choice, never by assuming an old name is still unique.
use super::{Origin, Target, config};
use crate::papers::{Paper, new_identity};
use std::{io, path::Path};

pub(in crate::styles) fn targets(cfg: &config::LibraryConfig) -> (Vec<Target>, Vec<Target>) {
    let searches = cfg
        .searches
        .iter()
        .map(|(name, expr)| {
            Target::Saved(
                name.clone(),
                expr.clone(),
                cfg.search_ids.get(name).cloned(),
            )
        })
        .collect();
    let views = cfg
        .views
        .iter()
        .filter(|(_, view)| view.filters.active())
        .map(|(name, view)| {
            Target::View(name.clone(), view.clone(), cfg.view_ids.get(name).cloned())
        })
        .collect();
    (searches, views)
}

impl Target {
    pub(in crate::styles) fn compatible(&self, origin: &Origin) -> bool {
        matches!(
            (self, origin),
            (Self::View(..), Origin::View(_) | Origin::NamedView { .. })
                | (
                    Self::Saved(..),
                    Origin::Search { .. } | Origin::NamedSearch { .. }
                )
        )
    }

    pub(super) fn matches(&self, settings: &config::LibraryConfig) -> bool {
        match self {
            Self::Saved(name, expr, id) => {
                settings.searches.get(name) == Some(expr)
                    && settings.search_ids.get(name) == id.as_ref()
            }
            Self::View(name, view, id) => {
                settings.views.get(name) == Some(view) && settings.view_ids.get(name) == id.as_ref()
            }
            Self::Collection(_) => false,
        }
    }

    fn bind_in(&mut self, settings: &mut config::LibraryConfig) -> io::Result<String> {
        if !self.matches(settings) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let (name, stored, ids) = match self {
            Self::Saved(name, _, id) => (name, id, &mut settings.search_ids),
            Self::View(name, _, id) => (name, id, &mut settings.view_ids),
            Self::Collection(_) => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if let Some(id) = stored {
            return Ok(id.clone());
        }
        let id = new_identity()?;
        ids.insert(name.clone(), id.clone());
        *stored = Some(id.clone());
        Ok(id)
    }

    pub(super) fn bind(&mut self, path: &Path) -> Result<(), &'static str> {
        if matches!(self, Self::Saved(_, _, None) | Self::View(_, _, None)) {
            let mut target = self.clone();
            config::update_library(path, |cfg| target.bind_in(cfg).map(drop)).map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    "batch-changed"
                } else {
                    "batch-settings"
                }
            })?;
            *self = target;
        }
        Ok(())
    }
}

/// A manual reassociation changes only the source after checking both the
/// shown paper and the exact selected definition again under the write lock.
pub(in crate::styles) fn rebind(
    db: &Path,
    name: &str,
    expected: &Paper,
    target: &Target,
) -> io::Result<Paper> {
    let mut next = expected.clone();
    let Some(origin) = &expected.origin else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    if !target.compatible(origin) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    config::update_library(db, |cfg| {
        if cfg.papers.get(name) != Some(expected) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let id = target.clone().bind_in(cfg)?;
        let source = target.name().to_owned();
        next.origin = Some(match origin {
            Origin::Search { filters, .. } | Origin::NamedSearch { filters, .. } => {
                Origin::NamedSearch {
                    name: source,
                    id,
                    filters: filters.clone(),
                }
            }
            Origin::View(_) | Origin::NamedView { .. } => Origin::NamedView { name: source, id },
            Origin::Collection { .. } => return Err(io::ErrorKind::InvalidInput.into()),
        });
        cfg.papers.insert(name.into(), next.clone());
        Ok(())
    })?;
    Ok(next)
}
