use super::*;
use reference_application::Library;
use reference_citation::quarto::Format;
use reference_domain::{Author, Bibliography, MetadataField, ReferenceKind};

type Test = Result<(), Box<dyn std::error::Error>>;

fn item() -> Bibliography {
    Bibliography {
        title: "A test".into(),
        kind: ReferenceKind::JournalArticle,
        year: Some(2024),
        authors: vec![Author::Organization("A group".into())],
        doi: Some("10.1234/sample".into()),
        pmid: Some("12345".into()),
        container_title: None,
        abstract_text: Some("private".into()),
        metadata: vec![MetadataField {
            name: "notes".into(),
            value: "private".into(),
            author: None,
        }],
    }
}

#[test]
fn portable_versions_do_not_restore_local_ids_or_write_permissions() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("NewA", &item())?;
    let work = SqliteStore::read_selection(&db, &[id])?.remove(0);
    let entry = Entry::new("OldA", &work)?;
    let mut old = Snapshot {
        schema: VERSION.into(),
        saved: 1,
        name: "Article".into(),
        target: "refs.json".into(),
        target_sha256: "a".repeat(64),
        format: store::ProjectFormat::Quarto(Format::CslJson),
        syntax: Syntax::Pandoc,
        style: Style::default(),
        entries: vec![entry],
        external: vec!["Adopted".into()],
        positions: None,
        evidence: Evidence::default(),
    };
    let file = dir.path().join("old.json");
    old.save(&file)?;
    assert!(old.save(&file).is_err());
    let raw = std::fs::read_to_string(&file)?;
    for field in [
        "private",
        "sqlite3",
        "word_identity",
        "auto",
        "reference_id",
    ] {
        assert!(!raw.contains(field));
    }
    let saved = Snapshot::load(&file)?;
    assert_eq!(saved, old);
    assert_eq!(saved.matches(&db)?, [("OldA".to_string(), Some(id))]);
    assert!(saved.compare(&saved).contains(label("record-same")));
    let new_db = dir.path().join("moved.sqlite3");
    let mut moved = Library::new(SqliteStore::open(&new_db)?);
    let mut unrelated = item();
    unrelated.title = "Different work".into();
    unrelated.doi = None;
    unrelated.pmid = None;
    moved.register("NewA", &unrelated)?;
    let new = moved.register("Other", &item())?;
    assert_ne!(id, new);
    // A matching title, DOI and PMID do not authorize changing a published ID.
    assert_eq!(saved.matches(&new_db)?, [("OldA".to_string(), None)]);
    let mut legacy = saved.clone();
    legacy.entries[0].csl["id"] = "NewA".into();
    assert_eq!(legacy.matches(&new_db)?, [("OldA".to_string(), Some(new))]);
    old.target_sha256 = "b".repeat(64);
    assert!(old.compare(&saved).contains(label("record-bytes")));
    old.entries[0].csl["title"] = "Changed".into();
    old.style.revision = "2".into();
    let diff = old.compare(&saved);
    assert!(diff.contains("OldA") && diff.contains(label("record-style")));
    assert_eq!(old.matches(&db)?[0].1, None);
    old.target = "../foreign.json".into();
    assert!(old.save(&dir.path().join("unsafe.json")).is_err());
    std::fs::write(&file, raw.replace("OldA", "invalid key"))?;
    assert!(Snapshot::load(&file).is_err());
    Ok(())
}

#[test]
fn portable_ids_disambiguate_duplicates_without_rebinding_or_hiding_conflicts() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("NewA", &item())?;
    let second = lib.register("Second", &item())?;
    let work = lib.detail(id)?.ok_or(BAD)?;
    let key = work.citation_key.public_id().ok_or(BAD)?;
    let other = lib.detail(second)?.ok_or(BAD)?;
    let mut entry = Entry::new(key, &work)?;
    let matched = |entry: &Entry| match_entries(&db, std::slice::from_ref(entry));
    assert_eq!(matched(&entry)?, [(key.into(), Some(id))]);
    entry.csl["PMID"] = "55555".into();
    assert_eq!(matched(&entry)?, [(key.into(), None)]);
    entry.csl["PMID"] = "12345".into();
    entry.csl["id"] = other.citation_key.public_id().ok_or(BAD)?.into();
    assert_eq!(matched(&entry)?, [(key.into(), None)]);
    entry.key = "OldA".into();
    entry.csl["id"] = "NewA".into();
    assert_eq!(matched(&entry)?, [("OldA".into(), None)]);
    let saved = Entry::new(key, &work)?;
    lib.move_to_trash(&[id])?;
    assert_eq!(matched(&saved)?, [(key.into(), None)]);
    Ok(())
}

#[test]
fn archived_output_and_locators_do_not_claim_a_false_match() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("alpha", &item())?;
    let target = dir.path().join("references.json");
    let project = &store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let work = lib.detail(id)?.ok_or(BAD)?;
    let key = work.citation_key.public_id().ok_or(BAD)?;
    let chapter = dir.path().join("body.qmd");
    let put = |text: &str| {
        std::fs::write(
            &chapter,
            format!("---\nbibliography: references.json\n---\n{text}\n"),
        )
    };
    let get = || {
        collect(
            &db,
            project,
            Style::default(),
            std::slice::from_ref(&chapter),
            false,
        )
    };
    put(&format!("[@{key}, p. 45]"))?;
    let base = get()?;
    let original = std::fs::read(&target)?;

    put(&format!("[@{key}, p. 99]"))?;
    let changed = get()?;
    let difference = changed.compare(&base);
    assert!(difference.contains(label("record-sites")));
    assert!(
        difference.contains("body.qmd")
            && difference.contains(&format!("@{key}"))
            && difference.contains("45")
            && difference.contains("99")
    );
    put("[@missing]")?;
    assert_eq!(get(), Err("record-unresolved"));
    put(&format!("[@{key}, p. 45]"))?;
    let old = SqliteStore::read_selection(&db, &[id])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "Unpublished title".into();
    lib.edit(&old, &edited)?;

    assert_eq!(get(), Err("record-drift"));
    assert_eq!(std::fs::read(&target)?, original);
    Ok(())
}

#[test]
fn evidence_tracks_chapter_edits_unknown_coverage_and_output_style() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("alpha", &item())?;
    let project = store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let work = lib.detail(id)?.ok_or(BAD)?;
    let key = work.citation_key.public_id().ok_or(BAD)?;
    let files = ["first", "second"].map(|folder| dir.path().join(folder).join("text.qmd"));
    let put = |path: &Path, s: &str| {
        std::fs::write(
            path,
            format!("---\nbibliography: ../references.json\n---\n{s}\n"),
        )
    };
    for (path, hint) in files.iter().zip(["\u{5c71}\u{7530}-2026", "Yamada-2026"]) {
        std::fs::create_dir(path.parent().ok_or(BAD)?)?;
        put(path, &format!("Company secret [@{{{key}--{hint}}}]"))?;
    }
    let get = || collect(&db, &project, Style::default(), &files, false);
    let old = get()?;
    let rows = old.positions.as_ref().ok_or(BAD)?;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.key == key));
    assert_eq!(old.entries.len(), 1);
    assert_eq!(old.entries[0].csl["id"], key);
    assert_ne!(rows[0].source, rows[1].source);
    let mut hidden = old.clone();
    hidden.hide_chapter_names()?;
    assert!(!serde_json::to_string(&hidden)?.contains("text.qmd"));
    let chapters = hidden.positions.as_ref().ok_or(BAD)?;
    assert_ne!(chapters[0].source, chapters[1].source);
    assert_eq!(chapters[1].source, hidden.evidence.sources[1].0);
    let file = dir.path().join("submission.json");
    old.save(&file)?;
    let serialized = std::fs::read_to_string(&file)?;
    assert!(!serialized.contains("Company secret") && !serialized.contains("first/"));
    lib.edit_labeled(&work, &work.bibliography, "New display label")?;
    put(&files[1], &format!("Revised [@{key}]"))?;
    let now = get()?;
    assert_eq!(now.positions, old.positions);
    assert_eq!(now.entries, old.entries);
    assert_eq!(old.matches(&db)?, [(key.into(), Some(id))]);
    let diff = now.compare(&Snapshot::load(&file)?);
    assert!(diff.contains(label("record-sources")));
    assert!(!diff.contains(label("record-sites")));
    let mut v1: serde_json::Value = serde_json::from_str(&serialized)?;
    v1["schema"] = "scrinium-project-1".into();
    v1.as_object_mut().ok_or(BAD)?.remove("evidence");
    std::fs::write(&file, serde_json::to_vec(&v1)?)?;
    let prior = Snapshot::load(&file)?;
    assert!(old.compare(&prior).contains(label("record-legacy")));
    assert!(!old.compare(&prior).contains(label("record-same")));
    put(&files[1], "[@missing]")?;
    let working = collect(&db, &project, Style::default(), &files, true)?;
    assert!(serde_json::to_string(&working)?.contains("missing"));
    assert!(!working.compare(&working).contains(label("record-same")));
    Ok(())
}

#[test]
fn link_copy_by_actual_bytes_and_revision_without_storing_paths() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("alpha", &item())?;
    for format in [Format::BibTex, Format::BibLaTex] {
        let base = tempfile::tempdir()?;
        let project = store::Project::archived(base.path(), &db, id, format)?;
        let mut snap = collect(&db, &project, Style::default(), &[], false)?;
        assert!(snap.associate(dir.path(), &project.path).is_err());
        snap.format = store::ProjectFormat::Word;
        let out = base.path().join("formatted.pdf");
        std::fs::write(&out, b"example output")?;
        let actual = reference_word_docx::review::Revision {
            id: "sample".into(),
            revision: "2".into(),
            locale: "ja-JP".into(),
        };
        receipts::remember(dir.path(), &snap, &out, &actual)?;
        let mut verified = snap.clone();
        verified.associate(dir.path(), &out)?;
        assert_eq!(
            verified.evidence.receipt,
            Some(receipts::Match::Unique(env!("CARGO_PKG_VERSION").into()))
        );
        assert_eq!(
            verified.evidence.effective.as_ref().ok_or(BAD)?.id,
            "sample"
        );
        assert!(verified.compare(&snap).contains(label("record-effective")));
        let mut changed = snap.clone();
        changed.entries[0].csl["title"] = "another".into();
        assert!(changed.associate(dir.path(), &out).is_err());
        std::fs::write(&out, b"external rendering")?;
        snap.associate(dir.path(), &out)?;
        assert!(snap.evidence.effective.is_none());
    }
    Ok(())
}

fn manuscript_record() -> Snapshot {
    Snapshot {
        schema: VERSION.into(),
        saved: 1,
        name: "Article".into(),
        target: "paper.odt".into(),
        target_sha256: "a".repeat(64),
        format: store::ProjectFormat::Odt,
        syntax: Syntax::Pandoc,
        style: Style::default(),
        entries: vec![Entry {
            key: "alpha".into(),
            csl: serde_json::json!({"id":"alpha","title":"Publication"}),
        }],
        external: Vec::new(),
        positions: Some(vec![Position {
            source: "paper.odt".into(),
            line: 1,
            ordinal: Some(1),
            key: "alpha".into(),
            page: None,
        }]),
        evidence: Evidence::default(),
    }
}

#[test]
fn identical_output_bytes_do_not_override_another_source_or_language() -> Test {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("receipts");
    let file = dir.path().join("first.odt");
    let copy = dir.path().join("second.odt");
    std::fs::write(&file, b"same content")?;
    std::fs::copy(&file, &copy)?;
    let a = manuscript_record();
    let mut b = a.clone();
    b.target_sha256 = "b".repeat(64);
    let revision = |locale: &str| reference_word_docx::review::Revision {
        id: "apa".into(),
        revision: "2".into(),
        locale: locale.into(),
    };
    let inspect = |source: &Snapshot| -> Outcome<Snapshot> {
        let mut fresh = source.clone();
        fresh.associate(&root, &file)?;
        Ok(fresh)
    };
    receipts::remember(&root, &a, &file, &revision("en-US"))?;
    receipts::remember(&root, &b, &copy, &revision("en-GB"))?;
    assert_eq!(inspect(&a)?.evidence.effective.ok_or(BAD)?.locale, "en-US");
    assert_eq!(inspect(&b)?.evidence.effective.ok_or(BAD)?.locale, "en-GB");
    receipts::remember(&root, &a, &copy, &revision("en-US"))?;
    assert!(inspect(&a)?.evidence.effective.is_some());
    receipts::remember(&root, &a, &copy, &revision("en-GB"))?;
    let mut ambiguous = inspect(&a)?;
    assert!(ambiguous.evidence.effective.is_none());
    let report = ambiguous.summary();
    assert!(report.contains(label("record-ambiguous")));
    let alternatives = ambiguous.options();
    assert!(alternatives.iter().any(|line| line.contains("en-US")));
    assert!(alternatives.iter().any(|line| line.contains("en-GB")));
    assert_eq!(inspect(&b)?.evidence.effective.ok_or(BAD)?.locale, "en-GB");
    let saved = dir.path().join("review.json");
    ambiguous.save(&saved)?;
    assert_eq!(Snapshot::load(&saved)?.summary(), report);
    assert!(!std::fs::read_to_string(&saved)?.contains("first.odt"));
    std::fs::write(&copy, b"external content")?;
    ambiguous.associate(&root, &copy)?;
    assert!(!ambiguous.summary().contains(label("record-ambiguous")));
    Ok(())
}

#[test]
fn old_receipts_lacking_render_inputs_cannot_confirm_a_style() -> Test {
    let dir = tempfile::tempdir()?;
    let mut source = manuscript_record();
    let file = dir.path().join("copy.odt");
    std::fs::write(&file, b"same content")?;
    let sha = store::fingerprint(&file)?;
    let receipt = serde_json::json!({
        "source":source.target_sha256,
        "references":"b".repeat(64),
        "output":sha,
        "style":{"id":"apa","revision":"2","locale":"en-US"}
    });
    std::fs::write(
        dir.path().join(format!("{sha}.json")),
        serde_json::to_vec(&receipt)?,
    )?;
    source.associate(dir.path(), &file)?;
    assert!(source.evidence.effective.is_none());
    assert!(source.summary().contains(label("record-receipt-old")));
    Ok(())
}

#[test]
fn output_tracks_cited_word_metadata_even_with_multiple_urls() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("paper.odt");
    crate::services::research::samples::seed(&db)?;
    let [alpha, beta] = crate::services::research::samples::keys(&db)?;
    let mut odt = craft_odf::PackageWriter::new(craft_odf::mime::TEXT);
    let content = format!(
        r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text><text:p>[[cite:{alpha}--Earlier-Label]]</text:p></office:text></office:body></office:document-content>"#
    );
    odt.file("content.xml", "text/xml", content.as_bytes());
    std::fs::write(&path, odt.finish()?)?;
    let project: store::Project = serde_json::from_value(serde_json::json!({
        "name":"Paper","format":"odt","syntax":"standard","path":path,
        "word_identity":SqliteStore::bind_word(&db)?,"digest":"",
        "ids":[1,2],"keys":[alpha, beta]
    }))?;
    let mut lib = Library::new(SqliteStore::open_existing(&db)?);
    let mut set_url = |id: i64, doi: &str| -> Test {
        let row = SqliteStore::read_selection(&db, &[ReferenceId(id)])?.remove(0);
        let mut data = row.bibliography.clone();
        data.metadata = [
            "https://example.net/article".to_owned(),
            format!("https://doi.org/10.1111/{doi}"),
        ]
        .map(|value| MetadataField {
            name: "url".into(),
            value,
            author: None,
        })
        .into();
        lib.edit(&row, &data)?;
        Ok(())
    };
    let capture = || collect(&db, &project, Style::default(), &[], false);
    set_url(1, "old")?;
    let original = capture()?;
    assert_eq!(original.positions.as_ref().ok_or(BAD)?.len(), 1);
    let out = dir.path().join("submission.pdf");
    std::fs::write(&out, b"synthetic")?;
    let style = reference_word_docx::review::Revision {
        id: "apa".into(),
        revision: "2".into(),
        locale: "en-US".into(),
    };
    receipts::remember(dir.path(), &original, &out, &style)?;
    set_url(2, "unrelated")?;
    let mut other = capture()?;
    other.associate(dir.path(), &out)?;
    assert_eq!(other.evidence.effective.as_ref().ok_or(BAD)?.id, "apa");
    set_url(1, "new")?;
    let mut changed = capture()?;
    assert_eq!(
        changed.associate(dir.path(), &out),
        Err("record-output-error")
    );
    assert!(changed.compare(&original).contains(&alpha));
    Ok(())
}

#[test]
fn sharing_a_record_omits_private_urls_without_altering_library_fields() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let mut data = item();
    let secret = "https://doi.org/10.1234/sample?token=PRIVATE";
    data.metadata.push(MetadataField {
        name: "url".into(),
        value: secret.into(),
        author: None,
    });
    let id = lib.register("alpha", &data)?;
    let project = store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let snapshot = collect(&db, &project, Style::default(), &[], true)?;
    let row = lib.detail(id)?.ok_or(BAD)?;
    assert_eq!(
        snapshot.evidence.conflicts,
        [row.citation_key.public_id().ok_or(BAD)?]
    );
    let save = dir.path().join("review.json");
    snapshot.save(&save)?;
    for file in [save, project.path] {
        let text = std::fs::read_to_string(&file)?;
        assert!(!text.contains("PRIVATE"));
        assert!(text.contains("10.1234/sample"));
    }
    let source = SqliteStore::read_selection(&db, &[id])?.remove(0);
    assert!(
        source
            .bibliography
            .metadata
            .iter()
            .any(|f| f.value == secret)
    );
    Ok(())
}

#[test]
fn working_copy_preserves_literal_unresolved_keys_only_at_observed_positions() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("alpha", &item())?;
    let project = store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let file = dir.path().join("body.qmd");
    let missing = "\u{5c71}\u{7530}2024";
    std::fs::write(
        &file,
        format!("---\nbibliography: references.json\n---\n[@{missing}]\n"),
    )?;
    let files = [file];
    let empty = collect(&db, &project, Style::default(), &[], true)?;
    assert!(!empty.summary().contains(label("record-clear")));
    assert!(empty.summary().contains(label("record-unscanned")));
    assert_eq!(
        collect(&db, &project, Style::default(), &files, false),
        Err("record-unresolved")
    );
    let mut work = collect(&db, &project, Style::default(), &files, true)?;
    assert_eq!(work.evidence.missing, [missing]);
    let save = dir.path().join("working.json");
    assert!(work.save(&save).is_err());
    work.evidence.working = true;
    work.save(&save)?;
    assert_eq!(Snapshot::load(&save)?, work);
    let invalid = dir.path().join("invalid.json");
    for token in ["missing key", "line\nbreak", &"k".repeat(1025), "*"] {
        work.positions.as_mut().ok_or(BAD)?[0].key = token.into();
        work.evidence.missing[0] = token.into();
        assert!(work.save(&invalid).is_err());
    }
    work.positions.as_mut().ok_or(BAD)?[0].key = missing.into();
    work.evidence.missing.clear();
    assert!(work.save(&invalid).is_err());
    Ok(())
}

#[test]
fn every_changed_position_is_searchable_even_beyond_the_first_twenty() -> Test {
    let mut before = manuscript_record();
    let mut after = before.clone();
    let site = before.positions.take().ok_or(BAD)?.remove(0);
    before.positions = Some(vec![site.clone(), site.clone()]);
    let mut many = vec![site.clone()];
    for n in 1..=60 {
        many.push(Position {
            source: format!("part{n}.qmd"),
            line: n,
            key: format!("Title{n}"),
            page: Some(format!("pp. {n}")),
            ..site.clone()
        });
    }
    after.positions = Some(many);
    let report = after.compare(&before);
    assert!(report.contains("part60.qmd"));
    let mut list = Listing::new(Vec::new(), &report);
    assert!(!list.visible().any(|(_, s)| s.contains("part60.qmd")));
    while list.advance() {}
    assert!(list.visible().any(|(_, s)| s.contains("part60.qmd")));
    list.filter("part60 + TITLE60");
    assert_eq!(list.count(), 1);
    assert!(list.visible().any(|(_, s)| s.contains("part60.qmd")));
    assert_eq!(report.lines().filter(|s| s.starts_with("- ")).count(), 1);
    assert_eq!(report.lines().filter(|s| s.starts_with("+ ")).count(), 60);
    Ok(())
}

#[test]
fn final_submission_requires_all_keys_and_complete_page_lists() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let id = lib.register("alpha", &item())?;
    let project = store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let files = [dir.path().join("paper.qmd")];
    let work = lib.detail(id)?.ok_or(BAD)?;
    let key = work.citation_key.public_id().ok_or(BAD)?;
    for (source, expected) in [
        (format!("@{key}-@unknown"), "record-unresolved"),
        (format!("[@{key}, pp. 3,\n4"), INCOMPLETE),
    ] {
        std::fs::write(
            &files[0],
            format!("---\nbibliography: references.json\n---\n{source}"),
        )?;
        assert_eq!(
            collect(&db, &project, Style::default(), &files, false),
            Err(expected)
        );
        let mut draft = collect(&db, &project, Style::default(), &files, true)?;
        assert!(draft.evidence.blocked());
        draft.evidence.working = true;
        let file = dir.path().join(format!("{expected}.json"));
        draft.save(&file)?;
        assert_eq!(Snapshot::load(&file)?, draft);
    }
    Ok(())
}

#[test]
fn output_candidates_past_the_first_twenty_can_be_inspected() -> Test {
    let dir = tempfile::tempdir()?;
    let mut source = manuscript_record();
    let copy = dir.path().join("output.pdf");
    std::fs::write(&copy, b"rendered")?;
    for n in 0..28 {
        let revision = reference_word_docx::review::Revision {
            id: format!("Style-{n:02}"),
            revision: "4".into(),
            locale: "en-US".into(),
        };
        receipts::remember(dir.path(), &source, &copy, &revision)?;
    }
    source.associate(dir.path(), &copy)?;
    let mut list = Listing::new(source.options(), "");
    assert_eq!(list.count(), 28);
    list.filter("style-27 EN-us");
    assert_eq!(list.count(), 1);
    assert!(list.visible().any(|(_, line)| line.contains("Style-27")));
    list.filter("style-27 404");
    assert_eq!(list.count(), 0);
    Ok(())
}

#[test]
fn selected_edition_is_distinct_from_automatic_lookup_and_validates_the_style() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("selection.json");
    let mut snap = manuscript_record();
    snap.evidence.output_sha256 = Some("e".repeat(64));
    snap.evidence.effective = Some(Style {
        id: "apa".into(),
        revision: "2".into(),
        locale: "ja-JP".into(),
    });
    let mut data = serde_json::to_value(&snap)?;
    data["evidence"]["receipt"] = serde_json::json!({"selected":"0.11.5"});
    std::fs::write(&file, serde_json::to_vec(&data)?)?;
    let inspected = Snapshot::load(&file)?;
    assert!(inspected.summary().contains(label("record-manual")));
    data["evidence"]["effective"] = serde_json::Value::Null;
    std::fs::write(&file, serde_json::to_vec(&data)?)?;
    assert!(Snapshot::load(&file).is_err());
    Ok(())
}

#[test]
fn manually_confirmed_editions_keep_provenance_and_reject_stale_choices() -> Test {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("formatted.pdf");
    std::fs::write(&output, b"rendered")?;
    let original = manuscript_record();
    let prepare = |snap: &Snapshot| -> Outcome<Snapshot> {
        let mut current = snap.clone();
        for locale in ["en-US", "ja-JP"] {
            receipts::remember(
                dir.path(),
                &current,
                &output,
                &reference_word_docx::review::Revision {
                    id: "manual".into(),
                    revision: "2".into(),
                    locale: locale.into(),
                },
            )?;
        }
        current.associate(dir.path(), &output)?;
        Ok(current)
    };
    let mut current = prepare(&original)?;
    let choices = current.choices()?;
    let mut list = Listing::new(choices.iter().map(receipts::Choice::caption).collect(), "");
    list.filter("ja-JP manual");
    let selected = &choices[list.visible().next().ok_or(BAD)?.0];
    let mut absent = original.clone();
    assert_eq!(selected.apply(&mut absent), Err("record-stale-choice"));
    let mut source = original.clone();
    source.target_sha256 = "c".repeat(64);
    assert_eq!(
        selected.apply(&mut prepare(&source)?),
        Err("record-stale-choice")
    );
    let mut refs = original.clone();
    refs.entries[0].csl["title"] = "corrected".into();
    assert_eq!(
        selected.apply(&mut prepare(&refs)?),
        Err("record-stale-choice")
    );
    selected.apply(&mut current)?;
    assert_eq!(
        current.evidence.effective.as_ref().ok_or(BAD)?.locale,
        "ja-JP"
    );
    assert!(current.summary().contains(label("record-manual")));
    let saved = dir.path().join("record.json");
    current.save(&saved)?;
    let restored = Snapshot::load(&saved)?;
    assert_eq!(restored, current);
    assert!(original.compare(&restored).contains(label("record-manual")));
    assert!(original.compare(&restored).contains("ja-JP"));
    std::fs::write(&output, b"a new output")?;
    assert_eq!(
        selected.apply(&mut prepare(&original)?),
        Err("record-stale-choice")
    );
    Ok(())
}

#[test]
fn submission_commands_protect_final_records_without_a_window() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let id = Library::new(SqliteStore::open(&db)?).register("alpha", &item())?;
    let project = store::Project::archived(dir.path(), &db, id, Format::CslJson)?;
    let path = dir.path().join("record.json");
    let submission = Request {
        db,
        project,
        style: Style::default(),
        chapters: Vec::new(),
        output: None,
        selected: None,
        hide_names: false,
        path: path.clone(),
    };
    let run = |task| {
        let snapshot = collect(
            &submission.db,
            &submission.project,
            Style::default(),
            &[],
            false,
        )?;
        submission.finish(task, snapshot)
    };
    assert!(run(Task::Check)?.status.contains(label("record-unscanned")));
    assert!(matches!(run(Task::Save), Err("record-required")));
    assert!(!path.exists());
    run(Task::Working)?;
    assert!(Snapshot::load(&path)?.evidence.working);
    let comparison = run(Task::Compare)?.comparison.ok_or(BAD)?;
    assert!(comparison.candidates.is_empty());
    assert!(matches!(run(Task::Working), Err(WRITE)));
    Ok(())
}
