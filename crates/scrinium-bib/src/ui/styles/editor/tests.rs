use super::*;

fn journal() -> History {
    let mut options = Options::default();
    options.citation.prefix = "(".into();
    options.citation.suffix = ")".into();
    options.bibliography.authors = true;
    options.doi = Some(true);
    History::new(options, Layouts::default())
}

#[test]
fn sample_navigation_does_not_change_layout_or_consume_undo() -> Result<(), String> {
    let mut draft = journal();
    let original = draft.current.values()?;
    assert_eq!(draft.example(), None);
    assert!(!draft.edit(Edit::Tab(Tab::Custom)));
    assert!(!draft.edit(Edit::Kind("thesis")));
    assert_eq!(
        draft.example().map(|e| (e.kind, e.sparse)),
        Some(("thesis", false))
    );
    assert!(!draft.edit(Edit::Sparse));
    assert_eq!(
        draft.example().map(|e| (e.kind, e.sparse)),
        Some(("thesis", true))
    );
    assert!(!draft.can_undo() && !draft.changed());
    assert!(draft.edit(Edit::Add("publisher")));
    assert!(!draft.edit(Edit::Kind("webpage")));
    assert_eq!(
        draft.example().map(|e| (e.kind, e.sparse)),
        Some(("webpage", true))
    );
    assert!(draft.edit(Edit::Undo));
    assert_eq!(
        draft.example().map(|e| (e.kind, e.sparse)),
        Some(("thesis", true))
    );
    assert!(!draft.edit(Edit::Tab(Tab::List)));
    assert_eq!(draft.example(), None);
    assert_eq!(draft.current.values()?, original);
    Ok(())
}

#[test]
fn punctuation_and_output_controls_affect_only_the_active_target() -> Result<(), String> {
    let mut draft = journal();
    assert!(!draft.edit(Edit::Text(Field::Minimum, "3".into())));
    assert!(!draft.edit(Edit::Url));
    draft.edit(Edit::Text(Field::Prefix, "[ ".into()));
    draft.edit(Edit::Text(Field::Suffix, " ]".into()));
    draft.edit(Edit::Raise);
    draft.edit(Edit::Tab(Tab::List));
    draft.edit(Edit::Text(Field::Delimiter, " / ".into()));
    draft.edit(Edit::Journal);
    draft.edit(Edit::Doi);
    draft.edit(Edit::Pages("minimal-two"));
    let (options, _) = draft.current.values()?;
    assert_eq!(options.citation.prefix, "[ ");
    assert_eq!(options.citation.suffix, " ]");
    assert!(options.citation.superscript);
    assert!(!options.bibliography.superscript);
    assert_eq!(options.bibliography.delimiter, " / ");
    assert!(options.journal_short);
    assert_eq!((options.doi, options.url), (Some(false), None));
    assert_eq!(options.page_range, "minimal-two");
    Ok(())
}

#[test]
fn author_threshold_preserves_partial_edits_and_blocks_both_preview_and_save() -> Result<(), String>
{
    let mut draft = journal();
    draft.edit(Edit::Tab(Tab::List));
    for (minimum, first) in [
        ("", "2"),
        ("1", "0"),
        ("3", "3"),
        ("5", "0"),
        ("0", "2"),
        ("10000", "2"),
        ("none", "2"),
    ] {
        draft.edit(Edit::Text(Field::Minimum, minimum.into()));
        draft.edit(Edit::Text(Field::First, first.into()));
        assert!(draft.current.values().is_err());
        assert!(draft.changed());
    }
    draft.edit(Edit::Tab(Tab::Citation));
    assert!(draft.current.values().is_err());
    draft.edit(Edit::Tab(Tab::List));
    assert_eq!(draft.current.text(Field::Minimum), Some("none"));
    draft.edit(Edit::Text(Field::Minimum, "3".into()));
    let (value, _) = draft.current.values()?;
    assert_eq!(
        (
            value.bibliography.et_al_min,
            value.bibliography.et_al_use_first
        ),
        (3, 2)
    );
    draft.edit(Edit::AllAuthors);
    assert_eq!(draft.current.values()?.0.bibliography.et_al_min, 0);
    Ok(())
}

#[test]
fn field_order_carries_its_own_conditional_affixes_across_types() -> Result<(), String> {
    let mut draft = journal();
    draft.edit(Edit::Tab(Tab::Custom));
    draft.edit(Edit::Kind("article-journal"));
    draft.edit(Edit::Add("title"));
    draft.edit(Edit::Add("issue"));
    draft.edit(Edit::Text(Field::Prefix, " (".into()));
    draft.edit(Edit::Text(Field::Suffix, ")".into()));
    draft.edit(Edit::Move(-1));
    assert!(!draft.edit(Edit::Move(-1)));
    assert!(!draft.edit(Edit::Add("title")));
    assert!(!draft.edit(Edit::Add("malformed")));
    draft.edit(Edit::Kind("book"));
    draft.edit(Edit::Add("title"));
    draft.edit(Edit::Add("ISBN"));
    draft.edit(Edit::Text(Field::Prefix, ". ISBN ".into()));
    draft.edit(Edit::Kind("article-journal"));
    let (_, layouts) = draft.current.values()?;
    let slots = &layouts["article-journal"];
    assert_eq!(
        slots[0],
        Slot {
            field: "issue".into(),
            prefix: " (".into(),
            suffix: ")".into()
        }
    );
    assert_eq!(slots[1].field, "title");
    assert_eq!(layouts["book"][1].prefix, ". ISBN ");
    draft.edit(Edit::Select(1));
    draft.edit(Edit::Delete);
    draft.edit(Edit::Delete);
    assert!(!draft.current.values()?.1.contains_key("article-journal"));
    assert!(draft.current.values()?.1.contains_key("book"));
    draft.edit(Edit::Kind("book"));
    draft.edit(Edit::Standard);
    assert!(draft.current.values()?.1.is_empty());
    draft.edit(Edit::Undo);
    assert_eq!(draft.current.values()?.1["book"][1].prefix, ". ISBN ");
    Ok(())
}

#[test]
fn undo_coalesces_typing_and_can_reverse_a_reset_to_the_opened_version() -> Result<(), String> {
    let mut draft = journal();
    let original = draft.current.values()?;
    assert!(!draft.edit(Edit::Tab(Tab::List)));
    assert!(!draft.can_undo());
    draft.edit(Edit::Text(Field::Prefix, "a".into()));
    draft.edit(Edit::Text(Field::Prefix, "ab".into()));
    draft.edit(Edit::Undo);
    assert_eq!(draft.current.values()?, original);
    draft.edit(Edit::Doi);
    draft.edit(Edit::Reset);
    assert_eq!(draft.current.values()?, original);
    draft.edit(Edit::Undo);
    assert_eq!(draft.current.values()?.0.doi, Some(false));
    draft.edit(Edit::Undo);
    assert!(!draft.changed());
    for _ in 0..100 {
        draft.edit(Edit::Raise);
    }
    assert!(draft.undo.len() <= 50);
    Ok(())
}

#[test]
fn punctuation_limits_count_scalar_values_and_preserve_spaces() {
    let mut draft = journal();
    draft.edit(Edit::Text(Field::Prefix, "\u{300c}".repeat(64)));
    assert!(draft.current.values().is_ok());
    draft.edit(Edit::Text(Field::Prefix, "a".repeat(65)));
    assert!(draft.current.values().is_err());
    draft.edit(Edit::Text(Field::Prefix, "\n".into()));
    assert!(draft.current.values().is_err());
    draft.edit(Edit::Text(Field::Prefix, " ".into()));
    assert_eq!(draft.current.text(Field::Prefix), Some(" "));
}

#[test]
fn last_added_field_stays_selected_until_restoring_original_layout() {
    let mut draft = journal();
    draft.edit(Edit::Tab(Tab::Custom));
    for (index, field) in layout::FIELDS.iter().enumerate() {
        draft.edit(Edit::Add(field));
        assert_eq!(draft.current.index, index);
    }
    assert!(!draft.edit(Edit::Move(1)));
    assert_eq!(draft.current.slots().len(), layout::FIELDS.len());
    draft.edit(Edit::Standard);
    assert_eq!(draft.current.index, 0);
    draft.edit(Edit::Undo);
    assert_eq!(draft.current.index, layout::FIELDS.len() - 1);
}

#[test]
fn unchanged_input_event_cannot_hide_the_first_undo() {
    let mut draft = journal();
    assert!(!draft.edit(Edit::Text(Field::Prefix, "(".into())));
    draft.edit(Edit::Text(Field::Prefix, "[".into()));
    assert!(draft.edit(Edit::Undo));
    assert_eq!(draft.current.text(Field::Prefix), Some("("));
}

#[test]
fn invalid_conditional_text_points_to_the_affected_type() {
    let mut draft = journal();
    draft.edit(Edit::Tab(Tab::Custom));
    draft.edit(Edit::Kind("book"));
    draft.edit(Edit::Add("title"));
    draft.edit(Edit::Text(Field::Suffix, ".".repeat(65)));
    draft.edit(Edit::Kind("chapter"));
    assert!(
        draft
            .current
            .values()
            .is_err_and(|msg| msg.contains(label("book")) && msg.contains(label("title")))
    );
}

#[test]
fn every_style_property_and_type_is_translated() {
    let mut keys = std::collections::HashSet::new();
    for row in
        include_str!("../../../../../reference-runtime/src/locale/styles/editor/ja.tsv").lines()
    {
        let pair = row.split_once('\t');
        assert!(
            pair.is_some_and(|(key, value)| keys.insert(key) && !value.trim().is_empty()),
            "{row}"
        );
    }
    for &key in layout::TYPES.iter().chain(layout::FIELDS) {
        assert_ne!(label(key), "?", "{key}");
    }
    for &(code, key) in PAGE_RANGES {
        assert_ne!(label(key), "?", "{code}");
    }
}
