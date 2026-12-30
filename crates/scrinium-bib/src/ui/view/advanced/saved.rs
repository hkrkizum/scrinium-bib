//! Saved searches retain the exact expression; applying it is a separate step.

use gpui::{App, Context, Window};
use std::collections::BTreeMap;

use super::{SearchDialog, SearchField, model};
use crate::ui::{
    config::LibraryConfig,
    presets::{Owner, Presets},
};

fn saved_query(text: &str) -> Result<String, &'static str> {
    if text.trim().is_empty() || !model::valid(text) {
        Err("saved-search-error")
    } else {
        Ok(text.to_owned())
    }
}

impl Owner for SearchDialog {
    type Value = String;
    const IDENTITIES: Option<crate::ui::presets::IdentityMap> = Some(|cfg| &mut cfg.search_ids);
    const TITLE: &'static str = "saved-searches";

    fn entries(settings: &mut LibraryConfig) -> &mut BTreeMap<String, String> {
        &mut settings.searches
    }

    fn presets(&mut self) -> &mut Presets<String> {
        &mut self.presets
    }

    fn current(&self, cx: &App) -> Result<String, &'static str> {
        saved_query(&self.query.read(cx).value())
    }

    fn restore(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let query = saved_query(&value)?;
        if let Some(form) = model::initial(SearchField::Advanced, &query) {
            self.load_rows(form, window, cx);
        } else {
            self.direct = true;
            self.rows.clear();
        }
        self.query
            .update(cx, |state, cx| state.set_value(query, window, cx));
        self.copied = false;
        self.export.changed();
        self.focus(window, cx);
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_search_keeps_raw_grouping_multiline_text_and_editability()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let db = directory.path().join("library.sqlite3");
        let text = "(title:Bird OR title:Tree)\nAND NOT tag:Test";
        let value = saved_query(text)?;
        crate::config::update_library(&db, |c| {
            c.searches.insert("Field".to_owned(), value);
            Ok(())
        })?;
        let stored = crate::config::library(&db)?
            .searches
            .remove("Field")
            .ok_or("search")?;
        assert_eq!(stored, text);
        assert!(model::initial(SearchField::Advanced, &stored).is_none());
        assert!(model::initial(SearchField::Advanced, &saved_query("author:Li")?).is_some());
        assert!(saved_query(" \n ").is_err());
        assert!(saved_query("title:/[/").is_err());
        Ok(())
    }
}
