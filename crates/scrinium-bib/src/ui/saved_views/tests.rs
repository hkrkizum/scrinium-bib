use super::*;
use crate::ui::{config, layout::Layout};
use reference_domain::{Label, LabelId, LabelKind};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn group() -> Label {
    Label {
        id: LabelId(41),
        kind: LabelKind::Tag,
        name: "Field".into(),
    }
}

fn applied() -> Query {
    Query {
        field: SearchField::Advanced,
        term: "(title:Bird OR title:Tree)\nAND NOT tag:Test".into(),
        pdf: PdfFilter::Without,
        sort: SearchSort::YearDescending,
        scope: Scope::Label(group().id),
        offset: 154,
        limit: 300,
        generation: 555,
    }
}

#[test]
fn reopen_named_view_restores_filters_and_order_without_pane_or_page_state() -> TestResult {
    let folder = tempfile::tempdir()?;
    let db = folder.path().join("library.sqlite3");
    let original = applied();
    let mut layout = Layout::load(&db);
    layout.columns.swap(1, 3);
    layout.columns[1].width = 342;
    layout.columns[0].visible = false;
    let saved = SavedView::capture(&original, &[group()], &layout)?;
    config::update_library(&db, |cfg| {
        cfg.searches.insert("Bird".into(), "title:Bird".into());
        cfg.views.insert("Bird".into(), saved);
        Ok(())
    })?;
    let mut other = Layout::load(&db);
    other.right = 442;
    other.columns.reverse();
    other.save()?;
    let cfg = config::library(&db)?;
    let saved = &cfg.views["Bird"];
    let renamed = Label {
        name: "Research".into(),
        ..group()
    };
    let query = saved.query(&[renamed])?;
    assert_eq!(query.scope, original.scope);
    assert_eq!(query.field, original.field);
    assert_eq!(query.term, original.term);
    assert_eq!(query.pdf, original.pdf);
    assert_eq!(query.sort, original.sort);
    assert_eq!(query.offset, 0);
    assert_eq!(query.limit, scrinium_model::pagination::PAGE_SIZE);
    assert_eq!(query.generation, 0);
    let (_, list) = presets::VIEWS
        .load(&db)?
        .open("Bird", &[group()], other.saved())?;
    let restored = Layout::restore(&db, &list).ok_or("layout")?;
    assert_eq!(restored.columns, layout.columns);
    assert_eq!(restored.right, other.right);
    assert_eq!(Layout::load(&db).columns, layout.columns);
    assert_eq!(cfg.searches["Bird"], "title:Bird");
    assert!(
        config::library(&folder.path().join("other.sqlite3"))?
            .views
            .is_empty()
    );
    Ok(())
}

#[test]
fn reopening_a_saved_view_does_not_revert_sidebar_changes_from_another_window() -> TestResult {
    let folder = tempfile::tempdir()?;
    let db = folder.path().join("library.sqlite3");
    let current = Layout::load(&db);
    let view = SavedView::capture(&applied(), &[group()], &current)?;
    config::update_library(&db, |cfg| {
        let mut newer = current.saved();
        newer.tag_order = vec![42, 41];
        cfg.list = Some(newer);
        cfg.views.insert("Bird".into(), view.clone());
        Ok(())
    })?;
    let (_, list) = presets::VIEWS
        .load(&db)?
        .open("Bird", &[group()], current.saved())?;
    let restored = Layout::restore(&db, &list).ok_or("layout")?;
    assert_eq!(Layout::load(&db).saved().tag_order, [42, 41]);
    assert_eq!(restored.saved().tag_order, [42, 41]);
    Ok(())
}

#[test]
fn a_missing_scope_or_changed_source_never_opens_all_works() -> TestResult {
    let folder = tempfile::tempdir()?;
    let db = folder.path().join("library.sqlite3");
    let layout = Layout::load(&db);
    let mut view = SavedView::capture(&applied(), &[group()], &layout)?;
    assert!(view.query(&[]).is_err());
    assert!(
        view.query(&[Label {
            id: LabelId(42),
            ..group()
        }])
        .is_err()
    );
    assert!(
        view.query(&[Label {
            kind: LabelKind::Collection,
            ..group()
        }])
        .is_err()
    );
    assert!(SavedView::capture(&applied(), &[], &layout).is_err());
    config::update_library(&db, |cfg| {
        cfg.views.insert("Changed".into(), view.clone());
        Ok(())
    })?;
    let original = presets::VIEWS.load(&db)?;
    config::update_library(&db, |cfg| {
        cfg.views.insert("Changed".into(), test_view());
        Ok(())
    })?;
    assert!(
        original
            .open("Changed", &[group()], layout.saved())
            .is_err()
    );
    assert!(config::library(&db)?.list.is_none());
    view.filters.term = "title:/[/".into();
    assert!(view.query(&[group()]).is_err());
    view.columns[1] = view.columns[0].clone();
    assert!(!view.valid());
    Ok(())
}

#[test]
fn all_literal_search_modes_and_scope_types_round_trip_exactly() -> TestResult {
    let mut query = applied();
    for (scope, pdf) in [
        (Scope::All, PdfFilter::All),
        (Scope::Trash, PdfFilter::With),
        (Scope::Label(group().id), PdfFilter::Without),
    ] {
        query.scope = scope;
        query.pdf = pdf;
        for field in [
            SearchField::Title,
            SearchField::Author,
            SearchField::Container,
            SearchField::Year,
            SearchField::Doi,
            SearchField::Pmid,
            SearchField::Abstract,
            SearchField::Tag,
            SearchField::CitationKey,
        ] {
            query.field = field;
            query.term = "  A OR B  ".into();
            let saved = Filters::capture(&query, Some(&group()))?;
            let loaded: Filters = toml::from_str(&toml::to_string(&saved)?)?;
            let restored = loaded.query();
            assert_eq!(restored.term, query.term);
            assert_eq!(restored.scope, scope);
            assert_eq!(restored.pdf, pdf);
            assert_eq!(restored.field, field);
        }
    }
    Ok(())
}

#[test]
fn invalid_layout_or_ambiguous_text_cannot_be_saved() {
    let view = test_view();
    let mut broken = view.clone();
    broken.columns.retain(|col| col.name != "title");
    assert!(!broken.valid());
    let mut broken = view.clone();
    broken.columns[0].width = 0;
    assert!(!broken.valid());
    let mut broken = view.clone();
    broken.columns[0].name = "unknown".into();
    assert!(!broken.valid());
    for text in ["bad\ntext", "bad\ttext", "bad\0text"] {
        let mut broken = view.clone();
        broken.filters.term = text.into();
        assert!(!broken.valid());
    }
    assert!(!Origin::View(" name ".into()).valid());
    assert!(!Origin::View("a".repeat(121)).valid());
    assert!(view.valid());
}

#[test]
fn all_headings_and_legacy_orders_round_trip_without_rewriting_on_read() -> TestResult {
    use reference_application::{SortColumn, SortDirection};
    use std::fs;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = config::library_path(&db);
    let layout = Layout::load(&db);
    let mut query = applied();
    let saved = SavedView::capture(&query, &[group()], &layout)?;
    config::update_library(&db, |cfg| {
        cfg.views.insert("Original".into(), saved);
        Ok(())
    })?;
    let old = fs::read_to_string(&path)?;
    assert!(old.contains("year_descending"));
    assert_eq!(
        config::library(&db)?.views["Original"].filters.sort,
        SearchSort::YearDescending
    );
    assert_eq!(fs::read_to_string(&path)?, old);
    for column in SortColumn::ALL {
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            query.sort = SearchSort::Column(column, direction);
            let saved = SavedView::capture(&query, &[group()], &layout)?;
            config::update_library(&db, |cfg| {
                cfg.views.insert("New".into(), saved);
                Ok(())
            })?;
            let cfg = config::library(&db)?;
            assert_eq!(cfg.views["New"].query(&[group()])?.sort, query.sort);
        }
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("library.toml.before-column-sort"))?,
        old
    );
    assert!(
        !dir.path()
            .join("library.toml.before-column-sort.1")
            .exists()
    );
    Ok(())
}

#[test]
fn multi_sort_survives_view_reopen_and_saves_the_single_order_once() -> TestResult {
    use reference_application::{SortColumn::*, SortDirection::*};
    use std::fs;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let original = SavedView::capture(&applied(), &[group()], &Layout::load(&db))?;
    config::update_library(&db, |cfg| {
        cfg.views.insert("Before".into(), original.clone());
        Ok(())
    })?;
    let old = fs::read(config::library_path(&db))?;
    let mut combined = original;
    let rules = [(Year, Descending), (Lead, Ascending), (Title, Descending)];
    combined.filters.sort = SearchSort::from_rules(&rules).ok_or("order")?;
    for name in ["First", "Second"] {
        config::update_library(&db, |cfg| {
            cfg.views.insert(name.into(), combined.clone());
            Ok(())
        })?;
        let reloaded = config::library(&db)?;
        assert_eq!(reloaded.views[name].query(&[group()])?.sort.rules(), rules);
    }
    assert_eq!(
        fs::read(dir.path().join("library.toml.before-multi-sort"))?,
        old
    );
    assert!(!dir.path().join("library.toml.before-multi-sort.1").exists());
    Ok(())
}
