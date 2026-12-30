use super::{
    data::{Dictionary, Entry, Variant},
    storage,
};
use crate::ui::styles::model::samples;
use reference_domain::{MetadataField, Reference, ReferenceKind};
use std::fs;

type Test = Result<(), Box<dyn std::error::Error>>;

fn field(work: &mut Reference, name: &str, value: &str) {
    work.bibliography.metadata.push(MetadataField {
        name: name.to_owned(),
        value: value.to_owned(),
        author: None,
    });
}

fn entry() -> Entry {
    Entry {
        title: "Journal of Fictional Archives".into(),
        issn: "1234-567X | 2345-6789".into(),
        aliases: "Lunar Archive | Old Archives".into(),
        nlm: "J Archive".into(),
        iso: "J. Arch.".into(),
        custom: "Archive Weekly".into(),
    }
}

fn dict(variant: Variant) -> Dictionary {
    Dictionary {
        variant,
        entries: vec![entry()],
    }
}

fn shorts(work: &Reference) -> Vec<&str> {
    work.bibliography
        .metadata
        .iter()
        .filter_map(|field| {
            (field.name == "journal-abbreviation" && field.author.is_none())
                .then_some(field.value.as_str())
        })
        .collect()
}

#[test]
fn stored_work_wins_by_default_and_explicit_modes_only_change_rendering_copies() -> Test {
    let original = samples(Some(0))?;
    for (mode, expected) in [
        (Variant::Stored, "J Fict Arch"),
        (Variant::Nlm, "J Archive"),
        (Variant::Iso, "J. Arch."),
        (Variant::Custom, "Archive Weekly"),
    ] {
        let mut works = original.clone();
        assert!(dict(mode).apply(&mut works).is_empty());
        assert_eq!(shorts(&works[0]), [expected]);
        assert_eq!(original[0].citation_key, works[0].citation_key);
        assert_eq!(
            original[0].bibliography.container_title,
            works[0].bibliography.container_title
        );
    }
    assert_eq!(shorts(&original[0]), ["J Fict Arch"]);
    let mut work = original.clone();
    work[0].bibliography.metadata.clear();
    assert!(dict(Variant::Stored).apply(&mut work).is_empty());
    assert_eq!(shorts(&work[0]), ["J Archive"]);
    Ok(())
}

#[test]
fn matching_is_exact_with_issn_annotations_and_aliases_but_not_book_titles() -> Test {
    let original = samples(Some(0))?;
    let mut works = vec![original[0].clone(); 6];
    for (work, title) in works.iter_mut().zip([
        " lunar  ARCHIVE ",
        "Old Archives",
        "Lunar Archive Supplement",
        "Unknown",
        "Old Archives",
        "Unrelated",
    ]) {
        work.bibliography.container_title = Some(title.into());
    }
    field(&mut works[3], "issn", "1234567x (Electronic)");
    works[4].bibliography.kind = ReferenceKind::Chapter;
    field(&mut works[5], "issn", "prefix1234567X");
    assert!(dict(Variant::Iso).apply(&mut works).is_empty());
    for i in [0, 1, 3] {
        assert_eq!(shorts(&works[i]), ["J. Arch."]);
    }
    for i in [2, 4, 5] {
        assert_eq!(shorts(&works[i]), ["J Fict Arch"]);
    }
    Ok(())
}

#[test]
fn ambiguity_and_missing_variants_keep_the_original_and_warn() -> Test {
    let mut dictionary = dict(Variant::Custom);
    dictionary.entries.push(Entry {
        title: "Lunar Archive".into(),
        issn: "3456-1234".into(),
        aliases: "Old Archives".into(),
        custom: String::new(),
        ..entry()
    });
    let mut works = samples(Some(0))?;
    works[0].bibliography.container_title = Some("Lunar Archive".into());
    let before = works.clone();
    let warnings = dictionary.apply(&mut works);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].id, works[0].id);
    assert_eq!(works, before);
    field(&mut works[0], "issn", "3456-1234");
    assert_eq!(dictionary.apply(&mut works).len(), 1);
    assert_eq!(shorts(&works[0]), ["J Fict Arch"]);
    dictionary.variant = Variant::Iso;
    assert!(dictionary.apply(&mut works).is_empty());
    assert_eq!(shorts(&works[0]), ["J. Arch."]);
    field(&mut works[0], "issn", "1234-567X");
    assert_eq!(dictionary.apply(&mut works).len(), 1);
    Ok(())
}

#[test]
fn selected_work_supplies_a_reviewable_entry_without_private_metadata() -> Test {
    let mut works = samples(Some(0))?;
    field(&mut works[0], "issn", "1234-567X (Print)");
    field(&mut works[0], "issn", "23456789 (Linking)");
    field(&mut works[0], "notes", "never publish this");
    let seed = Entry::from_work(&works[0]).ok_or("missing seed")?;
    assert_eq!(seed.title, entry().title);
    assert_eq!(seed.issn, "1234-567X | 2345-6789");
    assert_eq!(seed.nlm, "J Fict Arch");
    assert!(Entry::from_work(&samples(Some(1))?[0]).is_none());
    assert!(!seed.columns().join("\t").contains("never publish"));
    Ok(())
}

#[test]
fn teaching_recognizes_equivalent_serial_sets_and_only_suggests_missing_values() {
    let mut dictionary = dict(Variant::Custom);
    let seed = Entry {
        title: "Journal OF Fictional    Archives".into(),
        issn: "23456789|1234567x".into(),
        nlm: "J Fict Arch".into(),
        ..Entry::default()
    };
    assert_eq!(dictionary.teach(seed.clone()), (Some(0), entry()));
    dictionary.entries[0].nlm.clear();
    let (index, proposed) = dictionary.teach(seed);
    assert_eq!(index, Some(0));
    assert_eq!(proposed.nlm, "J Fict Arch");
    assert_eq!(proposed.custom, entry().custom);
    assert!(dictionary.entries[0].nlm.is_empty());
}

#[test]
fn save_is_durable_and_does_not_clobber_another_dialog_or_unknown_data() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("journals.toml");
    let before = storage::load(&path)?;
    let next = dict(Variant::Iso);
    storage::save(&path, &before, &next)?;
    assert_eq!(storage::load(&path)?, next);
    assert!(storage::save(&path, &before, &dict(Variant::Custom)).is_err());
    assert_eq!(storage::load(&path)?, next);
    fs::write(&path, "future=true")?;
    assert!(storage::save(&path, &next, &before).is_err());
    assert_eq!(fs::read_to_string(path)?, "future=true");
    Ok(())
}

#[test]
fn tsv_is_portable_mergeable_and_rejects_partial_or_conflicting_batches() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("journals.tsv");
    let mut initial = dict(Variant::Iso);
    initial.entries[0].custom = "\u{6708}\u{9762}\u{8a8c}".into();
    storage::export(&path, &initial)?;
    assert!(storage::export(&path, &initial).is_err());
    let raw = fs::read_to_string(&path)?;
    let text = format!("\u{feff}{}", raw.replace('\n', "\r\n"));
    fs::write(&path, text)?;
    let mut draft = Dictionary::default();
    draft.merge(storage::import(&path)?)?;
    draft.merge(storage::import(&path)?)?;
    assert_eq!(draft.entries, initial.entries);
    assert_eq!(draft.variant, Variant::Stored);
    let before = draft.clone();
    let mut conflict = entry();
    conflict.nlm = "another".into();
    assert!(draft.merge(vec![conflict.clone(), entry()]).is_err());
    assert_eq!(draft, before);
    draft.merge(vec![conflict.clone()])?;
    assert_eq!(draft.entries, [conflict]);
    for bad in [
        "unknown\n".to_owned(),
        raw.replace("1234-567X", "not-an-issn"),
        format!("{raw}bad\trow\n"),
        raw.replace("J Archive", "J\u{0} Archive"),
    ] {
        fs::write(&path, bad)?;
        assert!(storage::import(&path).is_err());
    }
    Ok(())
}

#[test]
fn panel_changes_only_a_specific_row_and_prevents_a_duplicate() -> Test {
    let mut draft = Dictionary::default();
    draft.put(None, entry())?;
    assert!(draft.entries[0].matches("1234567x"));
    assert!(draft.entries[0].matches("old arch"));
    let mut revised = entry();
    revised.nlm = "New journal".into();
    assert!(draft.put(None, revised.clone()).is_err());
    assert_eq!(draft.entries, [entry()]);
    draft.put(Some(0), revised.clone())?;
    let mut invalid = revised.clone();
    invalid.issn = "234".into();
    assert!(draft.put(Some(0), invalid).is_err());
    assert_eq!(draft.entries, [revised]);
    Ok(())
}

#[test]
fn mismatched_known_serials_and_renamed_journals_do_not_silently_override() -> Test {
    let mut works = samples(Some(0))?;
    field(&mut works[0], "issn", "1111-2222");
    let original = works.clone();
    let dictionary = dict(Variant::Custom);
    assert_eq!(dictionary.apply(&mut works).len(), 1);
    assert_eq!(original, works);
    Ok(())
}

#[test]
fn dictionary_only_changes_styles_that_request_a_short_journal_title() -> Test {
    use reference_citation::{BUILTINS, Cite, engine::render, output::Document};
    let mut works = samples(Some(0))?;
    assert!(dict(Variant::Custom).apply(&mut works).is_empty());
    let cluster = vec![Cite {
        id: works[0].id,
        page: None,
    }];
    for (style, expected) in [(BUILTINS[0], entry().custom), (BUILTINS[1], entry().title)] {
        let result = render(style, "", &works, std::slice::from_ref(&cluster))?;
        let doc = Document::new(&result.bibliography, result.hanging_indent)?;
        assert!(doc.plain.contains(&expected));
        assert!(doc.html.contains(&expected));
    }
    Ok(())
}
