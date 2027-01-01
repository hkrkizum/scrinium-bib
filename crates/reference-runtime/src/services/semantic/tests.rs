use super::model::*;
use crate::services::child::WorkerProgram;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn frozen_presets_and_custom_models_do_not_share_incompatible_vectors() -> Test {
    let mut identities = std::collections::BTreeSet::new();
    for i in 0..4 {
        let m = Model::preset(i, &std::env::temp_dir())?;
        m.validate()?;
        assert_eq!(m.dimension, if i < 2 { 384 } else { 768 });
        assert!(identities.insert(m.generation()?));
        let mut other = m.clone();
        other.threads = 2;
        other.batch = 3;
        assert_eq!(m.generation()?, other.generation()?);
        other.passage_prefix.clear();
        assert_ne!(m.generation()?, other.generation()?);
        other = m.clone();
        other.max_length /= 2;
        assert_ne!(m.generation()?, other.generation()?);
    }
    Ok(())
}

#[test]
fn local_profile_requires_an_explicit_finite_contract_and_no_plugin() -> Test {
    let dir = tempfile::tempdir()?;
    let mut m = Model::preset(1, dir.path())?;
    m.dimension = 1024;
    m.name = "local".into();
    let path = dir.path().join("model.toml");
    let config = toml::to_string(&m)?;
    std::fs::write(&path, &config)?;
    assert_eq!(Model::load(4, &path, 2, 1)?.dimension, 1024);
    std::fs::write(&path, format!("{config}\nplugin = 'untrusted'"))?;
    assert!(Model::load(4, &path, 2, 1).is_err());
    m.name = "x".repeat(250);
    m.revision = "y".repeat(250);
    assert!(m.validate().is_err());
    m.name = "local".into();
    m.revision = "r1".into();
    m.model_sha256.pop();
    assert!(m.validate().is_err());
    assert!(Model::load(0, dir.path(), 0, 2).is_err());
    Ok(())
}

#[test]
fn invalid_outputs_are_rejected_before_scoring() {
    for row in [
        vec![],
        vec![0., 0.],
        vec![f32::NAN, 0.],
        vec![2., 1.],
        vec![f32::INFINITY, 1.],
    ] {
        assert!(!unit(&row, 2));
    }
    assert!(unit(&[0.6, 0.8], 2));
}

#[test]
fn no_implicit_process_or_network_and_bounded_worker_messages() {
    assert!(super::engine::check_vectors(vec![vec![1.0, 0.0]], 2, 2).is_err());
    assert!(super::engine::check_vectors(vec![vec![1.0, 0.0]], 1, 3).is_err());
    assert!(super::engine::check_vectors(vec![vec![1.0, 0.0]], 1, 2).is_ok());
}

#[test]
fn real_offline_model_when_requested() -> Test {
    let Some(root) = std::env::var_os("SCRINIUM_TEST_E5") else {
        return Ok(());
    };
    use super::engine::{Encoder, Worker};
    let model = Model::load(0, std::path::Path::new(&root), 1, 2)?;
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut worker = Worker::start(&model, &stop, &WorkerProgram::default())?;
    let vectors = worker.encode(
        &[
            "query: exercise".into(),
            "passage: physical activity".into(),
        ],
        &stop,
    )?;
    assert_eq!(vectors.len(), 2);
    assert!(vectors.iter().all(|v| unit(v, 384)));
    assert_ne!(vectors[0], vectors[1]);
    stop.store(true, std::sync::atomic::Ordering::Release);
    assert!(worker.encode(&["query: exercise".into()], &stop).is_err());
    Ok(())
}

use super::{Corpus, Plan, active, corpus::fragments, install, prepare, run};
use reference_domain::{ReferenceId, discovery::Method};
use std::{path::Path, sync::atomic::AtomicBool};

fn seed(path: &Path) -> Result<Vec<ReferenceId>, Box<dyn std::error::Error>> {
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};
    let mut db = reference_storage::SqliteStore::open(path)?;
    let mut ids = Vec::new();
    for (n, title) in ["Boreal exercise", "Alpine sleep", "Running", "Memory"]
        .into_iter()
        .enumerate()
    {
        let paper = Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: title.into(),
            authors: vec![],
            year: Some(2020),
            container_title: None,
            doi: Some(format!("10.1234/test.{n}")),
            pmid: Some(format!("004{n}")),
            abstract_text: None,
            metadata: vec![],
        };
        ids.push(
            db.insert(&CitationKey::new(format!("item{n}")).ok_or("key")?, &paper)?
                .ok_or("id")?,
        );
    }
    Ok(ids)
}

#[test]
fn chunk_offsets_survive_column_breaks_and_multibyte_text() {
    let page = format!("{}\u{c}  next column", "\u{6c34}A".repeat(500));
    let ranges = fragments(&page, 100);
    assert!(ranges.len() > 10);
    let chars: Vec<_> = page.chars().collect();
    for range in &ranges {
        assert!(range.len() <= 100);
        assert!(!chars[range.clone()].contains(&'\u{c}'));
    }
    assert_eq!(
        chars[ranges.last().cloned().unwrap_or_default()]
            .iter()
            .collect::<String>(),
        "next column"
    );
}

#[test]
fn at06_disabled_semantics_do_not_allocate_cache_or_break_exact_ids() -> Test {
    use reference_storage::vectors::Cache;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let stop = AtomicBool::new(false);
    let mut job = Plan {
        method: Method::Semantic,
        term: "Boreal".into(),
        source: Corpus::Metadata,
        seeds: vec![],
    };
    assert!(run(&path, &job, &ids, &stop, |_, _| {}, None).is_err());
    job.method = Method::Hybrid;
    let out = run(&path, &job, &ids, &stop, |_, _| {}, None)?;
    assert_eq!(out.rows.len(), 1);
    assert!(out.fallback.is_some());
    job.method = Method::Keywords;
    for term in ["https://doi.org/10.1234/test.1", "PMID:0041", "item1"] {
        job.term = term.into();
        let result = run(&path, &job, &ids, &stop, |_, _| {}, None)?;
        assert_eq!(result.rows[0].work, ids[1]);
        assert!(result.rows[0].direct);
        assert!(
            run(&path, &job, &ids[..1], &stop, |_, _| {}, None)?
                .rows
                .iter()
                .all(|r| r.work == ids[0])
        );
    }
    assert_eq!(
        Cache::probe(&path)?,
        reference_storage::vectors::Status::Absent
    );
    Ok(())
}

#[test]
fn at07_scoped_recommendations_exclude_the_seed_and_keep_report_ids() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let job = Plan {
        method: Method::Keywords,
        term: String::new(),
        source: Corpus::Brief,
        seeds: vec![ids[0]],
    };
    let stop = AtomicBool::new(false);
    let before = std::fs::read(&path)?;
    assert!(
        run(&path, &job, &ids[..1], &stop, |_, _| {}, None)?
            .rows
            .is_empty()
    );
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn offline_switch_resume_and_japanese_query_when_requested() -> Test {
    let Some(root) = std::env::var_os("SCRINIUM_TEST_CUSTOM") else {
        return Ok(());
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let m = Model::load(4, Path::new(&root), 1, 1)?;
    let stop = AtomicBool::new(false);
    let probe = prepare(&path, &m, &ids, false, &stop)?;
    assert_eq!(probe.count, 4);
    let before = std::fs::read(&path)?;
    let interrupted = install(
        &path,
        &super::settings(&path)?,
        &m,
        &ids,
        false,
        &stop,
        |n, _| {
            if n == 1 {
                stop.store(true, std::sync::atomic::Ordering::Release)
            }
        },
    );
    assert!(interrupted.is_err());
    assert!(active(&path)?.is_none());
    stop.store(false, std::sync::atomic::Ordering::Release);
    let ready = install(
        &path,
        &super::settings(&path)?,
        &m,
        &ids,
        false,
        &stop,
        |_, _| {},
    )?;
    assert_eq!(ready.reused, 1);
    assert_eq!(active(&path)?.ok_or("not active")?.dimension, 5);
    let mut job = Plan {
        method: Method::Semantic,
        term: "\u{7761}\u{7720}".into(),
        source: Corpus::Brief,
        seeds: vec![],
    };
    let result = run(&path, &job, &ids[..3], &stop, |_, _| {}, None)?;
    assert_eq!(result.rows[0].work, ids[1]);
    assert!(result.rows.iter().all(|row| row.work != ids[3]));
    assert_eq!(result.reused, 3);
    job.method = Method::Hybrid;
    job.seeds = vec![ids[0]];
    job.term.clear();
    let result = run(&path, &job, &ids[..3], &stop, |_, _| {}, None)?;
    assert_eq!(result.rows[0].work, ids[2]);
    assert!(
        result
            .rows
            .iter()
            .all(|row| row.work != ids[0] && row.work != ids[3])
    );
    let mut invalid = m.clone();
    invalid.dimension = 6;
    assert!(
        install(
            &path,
            &super::settings(&path)?,
            &invalid,
            &ids,
            false,
            &stop,
            |_, _| {}
        )
        .is_err()
    );
    assert_eq!(active(&path)?.ok_or("lost prior model")?.dimension, 5);
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn switch_real_dimensions_and_find_the_correct_pdf_page_when_requested() -> Test {
    use reference_storage::{
        AttachmentMode, AttachmentRole, PdfState, SqliteStore, vectors::Cache,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let pdf = dir.path().join("test.pdf");
    std::fs::write(&pdf, b"%PDF-1.5\nbody\n%%EOF")?;
    let ids = seed(&path)?;
    let mut db = SqliteStore::open_existing(&path)?;
    let a = db.attach(ids[0], &pdf, AttachmentRole::Main, AttachmentMode::External)?;
    db.index_pdf(
        &db.pdf_source(a.id)?,
        PdfState::Ready,
        &[
            "alpine sleep memory".into(),
            "\u{c}  exercise running".into(),
        ],
    )?;
    drop(db);
    let stop = AtomicBool::new(false);
    for (i, variable, dim) in [
        (0, "SCRINIUM_TEST_E5", 384),
        (3, "SCRINIUM_TEST_BASE", 768),
        (4, "SCRINIUM_TEST_CUSTOM", 5),
    ] {
        let Some(root) = std::env::var_os(variable) else {
            continue;
        };
        let model = Model::load(i, Path::new(&root), 1, 2)?;
        let result = install(
            &path,
            &super::settings(&path)?,
            &model,
            &ids,
            true,
            &stop,
            |_, _| {},
        )?;
        assert_eq!((result.total, result.reused), (6, 0));
        assert_eq!(active(&path)?.ok_or("inactive")?.dimension, dim);
        let job = Plan {
            method: Method::Hybrid,
            term: "exercise".into(),
            source: Corpus::Pages,
            seeds: vec![],
        };
        let out = run(&path, &job, &ids, &stop, |_, _| {}, None)?;
        assert_eq!(out.reused, 2);
        assert!(out.fallback.is_none());
        assert_eq!(out.rows.len(), 1);
        let hit = out.rows[0]
            .lexical
            .as_ref()
            .and_then(|e| e.page.as_ref())
            .ok_or("missing page")?;
        assert_eq!((hit.page, hit.range.clone()), (2, 3..19));
        assert_eq!(hit.quote, "exercise running");
        let similarity = out.rows[0]
            .semantic
            .as_ref()
            .and_then(|e| e.page.as_ref())
            .ok_or("missing semantic page")?;
        assert_eq!(similarity, hit);
    }
    std::fs::write(pdf, b"%PDF-1.5\nreplaced\n%%EOF")?;
    let job = Plan {
        method: Method::Keywords,
        term: "exercise".into(),
        source: Corpus::Pages,
        seeds: vec![],
    };
    assert!(
        run(&path, &job, &ids, &stop, |_, _| {}, None)?
            .rows
            .is_empty()
    );
    Cache::open(&path)?.clear()?;
    assert!(active(&path)?.is_none());
    Ok(())
}

#[test]
fn maps_never_mix_generations_or_stale_and_current_title_vectors() -> Test {
    use reference_application::ReferenceStore;
    use reference_storage::{SqliteStore, vectors::Cache};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    seed(&path)?;
    let mut papers = SqliteStore::open_existing(&path)?.list()?;
    let model = Model::preset(0, dir.path())?;
    let generation = model.generation()?;
    assert!(super::cached_features(&path, &papers)?.is_none());
    let mut cache = Cache::open(&path)?;
    let mut vector = vec![0f32; model.dimension];
    for (i, paper) in papers.iter().enumerate() {
        vector.fill(0.);
        vector[i] = 1.;
        let key = format!("search:paper:{}", paper.id.0);
        cache.put(
            &generation,
            &key,
            &digest(paper.bibliography.title.as_bytes()),
            &vector,
        )?;
    }
    cache.activate(&generation, &serde_json::to_string(&model)?, &[])?;
    papers.reverse();
    let features = super::cached_features(&path, &papers)?.ok_or("cache")?;
    assert_eq!(features.rows[0], vector);
    assert!(features.label.contains("small"));
    papers[0].bibliography.abstract_text = Some("Updated".into());
    assert!(super::cached_features(&path, &papers).is_err());
    assert_eq!(
        super::cached_features(&path, &papers[1..])?
            .ok_or("subset")?
            .rows
            .len(),
        3
    );
    cache.disable()?;
    assert!(super::cached_features(&path, &papers)?.is_none());
    Ok(())
}

#[test]
fn analysis_uses_selection_order_and_keeps_links_separate_from_similarity() -> Test {
    use super::atlas::{Job, Output, Space, compute};
    use reference_domain::analysis::Label;
    use reference_domain::relations::Relation;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("study");
    let ids = seed(&path)?;
    let subset = [ids[2], ids[1], ids[0]];
    let labels = [Label::Unreviewed, Label::Exclude, Label::Include];
    let job = Job::Plot {
        labels: labels.to_vec(),
        groups: 2,
    };
    let Output::Plot { space, points } = compute(&path, &subset, job, false)? else {
        return Err("plot".into());
    };
    assert!(matches!(space, Space::Lexical));
    assert_eq!(points.len(), 3);
    assert!(points[0].priority.is_some());
    assert!(points[1..].iter().all(|p| p.priority.is_none()));
    let links = vec![
        (ids[1], ids[2], "Replication".to_owned()),
        (ids[2], ids[3], "Outside".to_owned()),
    ];
    let Output::Graph(graph) = compute(&path, &subset, Job::Graph(links), false)? else {
        return Err("graph".into());
    };
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].kind, Relation::ProjectLink);
    let Output::Pairs { candidates, .. } = compute(&path, &subset, Job::Pairs, false)? else {
        return Err("pairs".into());
    };
    assert!(candidates.rows.is_empty());
    assert_eq!(
        reference_storage::vectors::Cache::probe(&path)?,
        reference_storage::vectors::Status::Absent
    );
    Ok(())
}

#[test]
fn invalid_cache_is_a_failure_and_never_the_no_model_fallback() -> Test {
    use super::Failure;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let stop = AtomicBool::new(false);
    let job = Plan {
        method: Method::Hybrid,
        term: "sleep".into(),
        source: Corpus::Brief,
        seeds: vec![],
    };
    assert!(matches!(
        run(&path, &job, &ids, &stop, |_, _| {}, None)?.fallback,
        Some(Failure::NoModel)
    ));
    let cache = dir.path().join("db.vectors.sqlite3");
    std::fs::write(&cache, b"other data")?;
    assert!(active(&path).is_err());
    let found = run(&path, &job, &ids, &stop, |_, _| {}, None)?;
    assert!(matches!(found.fallback, Some(Failure::Model(_))));
    assert_eq!(found.rows.len(), 1);
    assert_eq!(std::fs::read(&cache)?, b"other data");
    Ok(())
}

#[test]
fn refresh_rechecks_equal_stamps_and_never_counts_the_previous_revision() -> Test {
    use super::{Failure, pdf};
    use reference_storage::{AttachmentMode, AttachmentRole, PdfState, SqliteStore};
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let file = dir.path().join("source.pdf");
    std::fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let ids = seed(&path)?;
    let mut db = SqliteStore::open_existing(&path)?;
    let pdf = db.attach(
        ids[0],
        &file,
        AttachmentRole::Main,
        AttachmentMode::External,
    )?;
    let stop = AtomicBool::new(false);
    let refresh =
        |force, decode: pdf::Decoder| pdf::refresh(&path, &ids, force, &stop, |_, _, _| {}, decode);
    assert!(matches!(
        refresh(false, |_, stop: &AtomicBool| {
            stop.store(true, Ordering::Release);
            Err(pdf::Decode::Stopped)
        }),
        Err(Failure::Stopped)
    ));
    assert_eq!(db.pdf_source(pdf.id)?.state, PdfState::Processing);
    stop.store(false, Ordering::Release);
    refresh(false, |_, _| Ok(vec![String::new(), "old body".into()]))?;
    refresh(false, |_, _| Err(pdf::Decode::Locked))?;
    let ready = db.pdf_source(pdf.id)?;
    assert_eq!(ready.state, PdfState::Ready);
    assert_eq!(ready.blank_pages, 1);
    let mtime = file.metadata()?.modified()?;
    std::fs::write(&file, b"%PDF-1.5\nnext\n%%EOF")?;
    std::fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(mtime)?;
    let old = pdf::literal(&path, &ids, "body", 10, &stop)?;
    assert_eq!(old.files[0].state, PdfState::Pending);
    assert!(old.hits.is_empty());
    refresh(false, |_, _| Ok(vec!["replacement text".into()]))?;
    let literal = pdf::literal(&path, &ids, "replacement", 10, &stop)?;
    assert_eq!(literal.files[0].state, PdfState::Ready);
    assert_ne!(literal.files[0].sha256, ready.sha256);
    assert_eq!(literal.hits.len(), 1);
    let job = Plan {
        method: Method::Keywords,
        term: "replacement".into(),
        source: Corpus::Pages,
        seeds: vec![],
    };
    let ranked = run(&path, &job, &ids, &stop, |_, _| {}, None)?;
    assert_eq!(ranked.files, literal.files);
    assert_eq!(ranked.rows.len(), 1);
    refresh(true, |_, _| Err(pdf::Decode::Locked))?;
    assert_eq!(db.pdf_source(pdf.id)?.state, PdfState::Protected);
    Ok(())
}

#[test]
fn hybrid_reads_only_the_winning_fragments_at_their_own_offsets() -> Test {
    use super::{Candidates, corpus};
    use reference_domain::discovery::Ranker;
    use reference_storage::{AttachmentMode, AttachmentRole, PdfState, SqliteStore};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let mut db = SqliteStore::open_existing(&path)?;
    for (i, pages) in [
        vec!["sleep sleep sleep".into()],
        vec![" sleep study".into(), "  other topic".into()],
        vec!["control".into()],
    ]
    .into_iter()
    .enumerate()
    {
        let file = dir.path().join(format!("{i}.pdf"));
        std::fs::write(&file, format!("%PDF-1.5\n{i}\n%%EOF"))?;
        let attachment = db.attach(
            ids[i],
            &file,
            AttachmentRole::Main,
            AttachmentMode::External,
        )?;
        db.index_pdf(&db.pdf_source(attachment.id)?, PdfState::Ready, &pages)?;
    }
    let stop = AtomicBool::new(false);
    let mut candidates = Candidates {
        ranker: Ranker::new(Method::Hybrid, "sleep"),
        positions: Vec::new(),
        papers: Vec::new(),
    };
    let files = corpus::visit(&path, Corpus::Pages, &ids, "sleep", &stop, 504, |items| {
        for item in items {
            candidates.push(item, None);
        }
        Ok(())
    })?;
    let scores = [Some(0.), Some(0.), Some(1.), Some(0.6)];
    let rows = candidates.finish(&path, &files, &scores, &stop)?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].work, ids[1]);
    let keyword = rows[0].lexical.as_ref().ok_or("missing lexical evidence")?;
    assert_eq!(keyword.terms, ["sleep"]);
    let first = keyword.page.as_ref().ok_or("missing keyword page")?;
    assert_eq!((first.page, first.range.clone()), (1, 1..12));
    assert_eq!(first.quote, "sleep study");
    let similarity = rows[0]
        .semantic
        .as_ref()
        .ok_or("missing semantic evidence")?;
    assert_eq!(similarity.score, 1.);
    assert!(similarity.terms.is_empty());
    let second = similarity.page.as_ref().ok_or("missing semantic page")?;
    assert_eq!((second.page, second.range.clone()), (2, 2..13));
    assert_eq!(second.quote, "other topic");
    assert_eq!(&first.sha256, &second.sha256);
    assert_eq!(first.attachment_id, second.attachment_id);
    Ok(())
}

#[test]
fn cancellation_releases_the_page_reader_before_processing_a_batch() -> Test {
    use super::{Failure, corpus};
    use reference_storage::{AttachmentMode, AttachmentRole, PdfState, SqliteStore};
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let file = dir.path().join("large.pdf");
    std::fs::write(&file, b"%PDF-1.5\npages\n%%EOF")?;
    let mut db = SqliteStore::open_existing(&path)?;
    let attachment = db.attach(
        ids[0],
        &file,
        AttachmentRole::Main,
        AttachmentMode::External,
    )?;
    let source = db.pdf_source(attachment.id)?;
    db.index_pdf(&source, PdfState::Ready, &vec!["sleep".into(); 257])?;
    let stop = AtomicBool::new(false);
    let mut seen = 0;
    let scan = corpus::visit(&path, Corpus::Pages, &ids, "", &stop, 504, |items| {
        seen += items.len();
        // A second connection can publish while the consumer is doing inference.
        db.index_pdf(&source, PdfState::Ready, &["changed".into()])?;
        stop.store(true, Ordering::Release);
        Ok(())
    });
    assert!(matches!(scan, Err(Failure::Stopped)));
    assert!((1..257).contains(&seen));
    Ok(())
}

#[test]
fn reused_worker_obeys_deadline_and_runtime_profile() -> Test {
    use super::pool::{Key, valid};
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("lib");
    let _ids = seed(&path)?;
    let mut model = Model::preset(0, tmp.path())?;
    std::fs::write(&model.model, b"abc")?;
    std::fs::write(&model.tokenizer, b"xyz")?;
    let key = Key::new(&path, &model, &WorkerProgram::default())?;
    assert!(valid(
        &key,
        &Key::new(&path, &model, &WorkerProgram::default())?,
        29
    ));
    assert!(!valid(&key, &key, 30));
    let program = WorkerProgram::from_path(std::env::current_exe()?)?;
    assert!(!valid(&key, &Key::new(&path, &model, &program)?, 0));
    model.threads += 1;
    assert!(!valid(
        &key,
        &Key::new(&path, &model, &WorkerProgram::default())?,
        0
    ));
    model.threads -= 1;
    std::fs::write(&model.model, b"replacement")?;
    assert!(!valid(
        &key,
        &Key::new(&path, &model, &WorkerProgram::default())?,
        0
    ));
    Ok(())
}

#[test]
fn work_limits_preserve_room_for_writing_and_do_not_change_generation() -> Test {
    use super::jobs::Budget;
    assert_eq!(Budget::Writing.threads(4), 2);
    assert_eq!(Budget::Balanced.threads(4), 3);
    assert_eq!(Budget::Burst.threads(4), 4);
    assert_eq!(Budget::Balanced.threads(1), 1);
    assert_eq!(Budget::Burst.threads(128), 64);
    let mut m = Model::preset(0, &std::env::temp_dir())?;
    let generation = m.generation()?;
    m.automatic = true;
    m.include_pdf = true;
    assert_eq!(m.generation()?, generation);
    Ok(())
}

fn automatic_pdf_library(path: &Path) -> Result<ReferenceId, Box<dyn std::error::Error>> {
    use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore, vectors::Cache};
    let id = seed(path)?[0];
    let file = path.with_extension("pdf");
    std::fs::write(&file, b"%PDF-1.7\nbody\n%%EOF")?;
    SqliteStore::open_existing(path)?.attach(
        id,
        file,
        AttachmentRole::Main,
        AttachmentMode::External,
    )?;
    let mut model = Model::preset(5, path.parent().ok_or("library directory")?)?;
    model.automatic = true;
    model.include_pdf = true;
    Cache::open(path)?.activate(&model.generation()?, &serde_json::to_string(&model)?, &[])?;
    Ok(id)
}

#[test]
fn overlapping_index_jobs_run_their_own_decoder() -> Test {
    use super::{
        jobs::{Change, enqueue},
        pdf::Decode,
    };
    use std::{
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    static FIRST: AtomicBool = AtomicBool::new(false);
    static RELEASE: AtomicBool = AtomicBool::new(false);
    static SECOND: AtomicBool = AtomicBool::new(false);
    fn wait(signal: &AtomicBool) -> bool {
        let start = Instant::now();
        while !signal.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        signal.load(Ordering::Acquire)
    }
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let first = automatic_pdf_library(&a)?;
    let second = automatic_pdf_library(&b)?;
    enqueue(&a, Change::Paper(first), |_, _| {
        FIRST.store(true, Ordering::Release);
        wait(&RELEASE);
        Err(Decode::Stopped)
    });
    assert!(wait(&FIRST));
    enqueue(&b, Change::Paper(second), |_, _| {
        SECOND.store(true, Ordering::Release);
        Err(Decode::Stopped)
    });
    RELEASE.store(true, Ordering::Release);
    assert!(wait(&SECOND), "the first decoder took the second job");
    Ok(())
}

#[test]
fn background_coalesces_changes_and_never_activates_a_model() -> Test {
    use super::jobs::{Change, Execution, Pending};
    let mut queue = Pending::default();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lib");
    let ids = seed(&path)?;
    let execution = Execution::host(|_, _| Err(super::pdf::Decode::Failed));
    for _ in 0..3 {
        queue.add(&path, Change::Paper(ids[0]), &execution);
    }
    assert_eq!(queue.len(), 1);
    let stop = AtomicBool::new(false);
    let update = || super::jobs::update(&path, Change::Paper(ids[0]), &stop, &execution);
    update()?;
    assert!(active(&path)?.is_none());
    if let Some(root) = std::env::var_os("SCRINIUM_TEST_CUSTOM") {
        let mut model = Model::load(4, Path::new(&root), 1, 1)?;
        model.automatic = true;
        install(
            &path,
            &super::settings(&path)?,
            &model,
            &ids[1..],
            false,
            &stop,
            |_, _| {},
        )?;
        update()?;
        let docs = reference_storage::SqliteStore::read_selection(&path, &ids)?;
        assert_eq!(
            super::cached_features(&path, &docs)?
                .ok_or("cache")?
                .rows
                .len(),
            4
        );
    }
    Ok(())
}

#[test]
fn bm25_survives_reopen_tampering_text_edits_and_cjk_scope_changes() -> Test {
    use reference_domain::discovery::Ranker;
    use reference_storage::terms::TermCache;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lib");
    let _ids = seed(&path)?;
    let text = "alpha alpha \u{65e5}\u{672c}\u{8a9e}";
    for term in ["alpha", "\u{672c}", "\u{65e5}\u{672c}"] {
        let mut ordinary = Ranker::new(Method::Keywords, term);
        let mut cached = Ranker::new(Method::Keywords, term);
        let singles = cached.singles();
        let mut cache = TermCache::open(&path)?;
        let key = cache.block([text], singles);
        let data = Ranker::frequencies(text, singles);
        cache.save(&[(key, data)])?;
        drop(cache);
        let cache = TermCache::open(&path)?;
        assert!(cache.fetch(&cache.block(["edited"], singles))?.is_none());
        let loaded = cache.fetch(&key)?.ok_or("missing")?;
        assert!(!cached.push_index(42, &[0, 1], false));
        for id in 0..3 {
            ordinary.push(id, text, false);
            assert!(cached.push_index(id, &loaded, false));
        }
        ordinary.push(5, "other", true);
        cached.push(5, "other", true);
        assert_eq!(ordinary.finish(&[], 10), cached.finish(&[], 10));
    }
    Ok(())
}

#[test]
fn bm25_blocks_bind_order_and_boundaries_and_reject_missing_rows() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lib");
    let _ids = seed(&path)?;
    let cache = reference_storage::terms::TermCache::open(&path)?;
    let key = cache.block(["a", "bc"], false);
    assert_ne!(key, cache.block(["ab", "c"], false));
    assert_ne!(key, cache.block(["bc", "a"], false));
    assert_ne!(key, cache.block(["a", "bc"], true));
    let data = [1, 0, 0, 0, 12, 0, 0, 0, 0];
    assert_eq!(
        super::terms::unpack(&data, 2),
        Some(vec![&data[4..5], &data[9..]])
    );
    assert!(super::terms::unpack(&data, 1).is_none());
    assert!(super::terms::unpack(&data[..8], 2).is_none());
    assert!(super::terms::unpack(&[255; 4], 1).is_none());
    Ok(())
}

#[test]
fn candle_profile_is_pinned_and_separate_from_onnx() -> Test {
    let dir = tempfile::tempdir()?;
    let model = Model::load(5, dir.path(), 2, 1)?;
    assert_eq!(model.model, dir.path().join("model.safetensors"));
    assert!(model.label().contains("Candle"));
    let saved: Model = serde_json::from_slice(&serde_json::to_vec(&model)?)?;
    assert_eq!(saved.preset_index(), Some(5));
    let onnx = Model::load(1, dir.path(), 2, 1)?;
    assert_ne!(onnx.generation()?, model.generation()?);
    assert!(!serde_json::to_string(&onnx)?.contains("candle"));
    let mut changed = model.clone();
    changed.dimension = 768;
    assert!(changed.validate().is_err());
    changed = model;
    changed.model_sha256 = onnx.model_sha256;
    assert!(changed.validate().is_err());
    Ok(())
}

#[test]
fn unavailable_workers_do_not_probe_python_or_the_current_executable() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let context = super::Inference::new(&path, WorkerProgram::unavailable());
    let stop = AtomicBool::new(false);
    for choice in [0, 5, Model::STANDARD] {
        let model = Model::preset(choice, dir.path())?;
        assert!(matches!(
            context.prepare(&model, &ids, false, &stop),
            Err(super::Failure::Worker)
        ));
    }
    Ok(())
}

#[test]
fn candle_dispatch_uses_the_same_executable_and_never_loads_unverified_files() -> Test {
    let dir = tempfile::tempdir()?;
    let model = Model::load(5, dir.path(), 2, 1)?;
    let cmd = super::engine::command(&model, &WorkerProgram::default())?;
    assert_eq!(cmd.get_program(), std::env::current_exe()?);
    assert_eq!(
        cmd.get_args().next(),
        Some(std::ffi::OsStr::new("--candle-worker"))
    );
    std::fs::write(&model.model, b"wrong weights")?;
    std::fs::write(&model.tokenizer, b"wrong tokenizer")?;
    let request = serde_json::to_string(&model)? + "\n";
    assert!(super::native::serve("candle", request.as_bytes(), &mut Vec::new()).is_err());
    let invalid = serde_json::to_string(&Model::preset(1, dir.path())?)? + "\n";
    assert!(super::native::serve("candle", invalid.as_bytes(), &mut Vec::new()).is_err());
    Ok(())
}

#[test]
fn prewarm_only_for_selected_neural_queries_and_reuse_process() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let ids = seed(&path)?;
    let stop = AtomicBool::new(false);
    let warm = |method| super::prewarm(&path, method, false, &stop);
    assert!(!warm(Some(Method::Hybrid))?);
    let Some(root) = std::env::var_os("SCRINIUM_TEST_CUSTOM") else {
        return Ok(());
    };
    let model = Model::load(4, Path::new(&root), 1, 1)?;
    install(
        &path,
        &super::settings(&path)?,
        &model,
        &ids,
        false,
        &stop,
        |_, _| {},
    )?;
    super::pool::clear();
    assert!(!warm(None)?);
    assert!(!warm(Some(Method::Keywords))?);
    assert!(super::pool::idle_pid().is_none());
    assert!(warm(Some(Method::Semantic))?);
    let pid = super::pool::idle_pid().ok_or("worker missing")?;
    let plan = Plan {
        method: Method::Hybrid,
        term: "sleep".into(),
        source: Corpus::Brief,
        seeds: vec![],
    };
    run(&path, &plan, &ids, &stop, |_, _| {}, None)?;
    assert_eq!(super::pool::idle_pid(), Some(pid));
    stop.store(true, std::sync::atomic::Ordering::Release);
    assert!(!warm(Some(Method::Hybrid))?);
    Ok(())
}

#[test]
fn prepared_pdf_blocks_survive_scope_changes_and_only_refresh_modified_files() -> Test {
    use super::{Failure, pdf, precompute_pages};
    use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("papers");
    let ids = seed(&path)?;
    let mut db = SqliteStore::open_existing(&path)?;
    for id in &ids[..2] {
        let file = dir.path().join(format!("{}.pdf", id.0));
        std::fs::write(&file, format!("%PDF-1.5\n{}\n%%EOF", id.0))?;
        db.attach(*id, &file, AttachmentRole::Main, AttachmentMode::External)?;
    }
    let stop = AtomicBool::new(false);
    pdf::refresh(
        &path,
        &ids,
        false,
        &stop,
        |_, _, _| {},
        |bytes, _| Ok(vec![format!("exercise {}", bytes[9])]),
    )?;
    let prepare = |ids: &[ReferenceId]| {
        precompute_pages(&path, ids, &stop, |_| {}).map(|summary| {
            assert_eq!(ids.len().min(2), summary.files.len());
            (summary.total, summary.reused)
        })
    };
    assert_eq!(prepare(&ids)?, (2, 0));
    assert_eq!(prepare(&ids[..1])?, (1, 1));
    let plan = Plan {
        method: Method::Keywords,
        term: "exercise".into(),
        source: Corpus::Pages,
        seeds: vec![],
    };
    assert_eq!(
        run(&path, &plan, &ids, &stop, |_, _| {}, None)?.rows.len(),
        2
    );
    pdf::refresh(
        &path,
        &ids[..1],
        true,
        &stop,
        |_, _, _| {},
        |_, _| Ok(vec!["replacement".into()]),
    )?;
    assert_eq!(prepare(&ids)?, (2, 1));
    assert_eq!(
        run(&path, &plan, &ids, &stop, |_, _| {}, None)?.rows.len(),
        1
    );
    stop.store(true, Ordering::Release);
    assert!(matches!(prepare(&ids), Err(Failure::Stopped)));
    Ok(())
}

#[test]
fn rten_worker_needs_no_python_and_rejects_bad_weights_and_other_engines() -> Test {
    let dir = tempfile::tempdir()?;
    let model = Model::load(Model::STANDARD, dir.path(), 2, 1)?;
    let cmd = super::engine::command(&model, &WorkerProgram::default())?;
    assert_eq!(cmd.get_program(), std::env::current_exe()?);
    assert_eq!(
        cmd.get_args().next(),
        Some(std::ffi::OsStr::new("--rten-worker"))
    );
    assert!(
        cmd.get_envs()
            .any(|(k, v)| k == "RTEN_NUM_THREADS" && v == Some(std::ffi::OsStr::new("2")))
    );
    std::fs::write(&model.model, b"wrong weights")?;
    std::fs::write(&model.tokenizer, b"wrong tokenizer")?;
    for m in [
        model,
        Model::preset(0, dir.path())?,
        Model::preset(5, dir.path())?,
    ] {
        let request = serde_json::to_string(&m)? + "\n";
        let mut output = Vec::new();
        assert!(super::native::serve("rten", request.as_bytes(), &mut output).is_err());
        assert!(output.is_empty());
    }
    Ok(())
}

// The verify-model task runs just this test in its own nextest process.
// Missing local files must fail the task, while ordinary CI needs no weights.
#[test]
fn rten_candidate_round_trip() -> Test {
    let Some(candidate) = std::env::var_os("SCRINIUM_RTEN_CANDIDATE") else {
        return Ok(());
    };
    let root = std::env::var_os("SCRINIUM_TEST_RTEN").ok_or("missing model directory")?;
    let model = Model::load(Model::STANDARD, Path::new(&root), 2, 1)?;
    let binary = Path::new(&candidate);
    assert!(binary.is_absolute() && binary.is_file());
    let program = WorkerProgram::from_path(binary)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let inference = super::Inference::new(&path, program);
    let ids = seed(&path)?;
    let stop = AtomicBool::new(false);
    let shown = super::settings(&path)?;
    assert_eq!(
        inference.prepare(&model, &ids, false, &stop)?.count,
        ids.len()
    );
    assert!(active(&path)?.is_none());
    let ready = inference.install(&shown, &model, &ids, false, &stop, |_, _| {})?;
    assert_eq!((ready.total, ready.reused), (ids.len(), 0));
    let search = || -> Result<Vec<ReferenceId>, Box<dyn std::error::Error>> {
        assert_eq!(
            active(&path)?.ok_or("not active")?.generation()?,
            model.generation()?
        );
        let plan = Plan {
            method: Method::Hybrid,
            term: "Boreal exercise".into(),
            source: Corpus::Brief,
            seeds: vec![],
        };
        let out = inference.run(&plan, &ids, &stop, |_, _| {}, None)?;
        assert!(out.fallback.is_none() && out.model.is_some());
        assert_eq!(out.reused, ids.len());
        let first = out.rows.first().ok_or("no search hits")?;
        assert_eq!(first.work, ids[0]);
        assert!(first.semantic.is_some() && first.lexical.is_some());
        Ok(out.rows.into_iter().map(|row| row.work).collect())
    };
    let before = search()?;
    super::pool::clear();
    assert!(super::pool::idle_pid().is_none());
    assert_eq!(before, search()?);
    super::pool::clear();
    println!(
        "RTen candidate: {} {} indexed={} searches=2 hits={} worker_restarts=1",
        model.name,
        model.revision,
        ids.len(),
        before.len()
    );
    Ok(())
}

#[test]
fn rten_real_graph_is_single_input_and_repeatable_when_requested() -> Test {
    let Some(root) = std::env::var_os("SCRINIUM_TEST_RTEN") else {
        return Ok(());
    };
    let m = Model::load(Model::STANDARD, Path::new(&root), 2, 1)?;
    let mut frames = serde_json::to_string(&m)? + "\n";
    let one = "{\"texts\":[\"query: memory\"]}\n";
    frames.push_str(one);
    frames.push_str(one);
    frames.push_str("{\"texts\":[\"a\",\"b\"]}\n");
    let mut output = Vec::new();
    assert!(super::native::serve("rten", frames.as_bytes(), &mut output).is_err());
    let lines = String::from_utf8(output)?;
    let replies = lines
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["backend"], "rten");
    assert_eq!(replies[1], replies[2]);
    let vectors: Vec<Vec<f32>> = serde_json::from_value(replies[1]["vectors"].clone())?;
    super::engine::check_vectors(vectors, 1, 384)?;
    Ok(())
}

#[test]
fn cleanup_is_bound_to_the_exact_preview_and_preserves_search_and_similarity() -> Test {
    use reference_storage::{SqliteStore, vectors::Cache};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let ids = seed(&path)?;
    let model = Model::preset(0, dir.path())?;
    let generation = model.generation()?;
    let mut cache = Cache::open(&path)?;
    cache.activate(&generation, &serde_json::to_string(&model)?, &[])?;
    let current = SqliteStore::read_selection(&path, &ids)?;
    let stamp = digest(super::brief(&current[0]).as_bytes());
    let key = format!("paper:{}", ids[0].0);
    let search = format!("search:{key}");
    let similar = format!("similar:{key}");
    cache.put(&generation, &search, "older", &[1.])?;
    cache.put(&generation, &search, &stamp, &[1.])?;
    cache.put(&generation, &similar, &stamp, &[1.])?;
    let shown = super::settings(&path)?;
    let stop = AtomicBool::new(false);
    let preview = super::inspect(&path, &shown, &ids, &stop, None)?;
    assert_eq!(preview.count(), 1);
    cache.put(&generation, &search, "other", &[1.])?;
    assert!(matches!(
        super::inspect(&path, &shown, &ids, &stop, Some(&preview)),
        Err(super::Failure::Stale)
    ));
    let preview = super::inspect(&path, &shown, &ids, &stop, None)?;
    assert_eq!(preview.count(), 2);
    super::inspect(&path, &shown, &ids, &stop, Some(&preview))?;
    assert_eq!(super::settings(&path)?.usage.active, 2);
    assert_eq!(cache.get(&generation, &search, &stamp, 1)?, Some(vec![1.]));
    assert_eq!(cache.get(&generation, &similar, &stamp, 1)?, Some(vec![1.]));
    Ok(())
}

#[test]
fn perf_q04_cache_boundaries() -> Test {
    use super::{Failure, engine::Encoder, run_with};
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};
    use reference_storage::{SqliteStore, vectors::Cache};
    use std::{cell::Cell, sync::atomic::Ordering};

    // A single controlled failure, after the first cache window was committed.
    // The encoder is deterministic. Nothing loads model files or talks to a network.
    #[derive(Default)]
    struct Counters {
        starts: Cell<usize>,
        drops: Cell<usize>,
        encoded: Cell<usize>,
    }
    struct Fixed<'a>(&'a Counters);
    impl Drop for Fixed<'_> {
        fn drop(&mut self) {
            self.0.drops.set(self.0.drops.get() + 1);
        }
    }
    impl Encoder for Fixed<'_> {
        fn encode(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, String> {
            if self.0.encoded.get() == 128 && self.0.starts.get() == 1 {
                stop.store(true, Ordering::Release);
                return Err("test cancellation".into());
            }
            self.0.encoded.set(self.0.encoded.get() + texts.len());
            Ok(texts
                .iter()
                .map(|t| {
                    if t.ends_with("blue") {
                        vec![0., 1.]
                    } else {
                        vec![1., 0.]
                    }
                })
                .collect())
        }
    }
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("library");
    let mut db = SqliteStore::open(&path)?;
    let mut ids = Vec::new();
    for i in 0..259 {
        let title = if i == 256 || i == 257 {
            "Trial blue"
        } else {
            "Trial green"
        };
        let paper = Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: title.into(),
            authors: vec![],
            year: Some(2026),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: vec![],
        };
        ids.push(
            db.insert(&CitationKey::new(format!("q04x{i}")).ok_or("key")?, &paper)?
                .ok_or("id")?,
        );
    }
    drop(db);
    let mut model = Model::preset(0, tmp.path())?;
    model.dimension = 2;
    model.batch = 16;
    Cache::open(&path)?.activate(&model.generation()?, &serde_json::to_string(&model)?, &[])?;
    // Switching ranking while browsing recommendations must not speculatively
    // boot a model, even before determining whether a seed is cached.
    for method in [Method::Hybrid, Method::Semantic] {
        assert!(!super::prewarm(
            &path,
            Some(method),
            true,
            &AtomicBool::new(false)
        )?);
    }
    let c = Counters::default();
    let start = |_: &Path, _: &Model, _: &AtomicBool| {
        c.starts.set(c.starts.get() + 1);
        Ok(Fixed(&c))
    };
    let stop = AtomicBool::new(false);
    let plan = |n: usize, method| Plan {
        source: Corpus::Brief,
        method,
        term: String::new(),
        seeds: ids[..n].to_vec(),
    };
    let run_fixed = |n, method| {
        run_with(
            &path,
            &plan(n, method),
            &ids,
            &stop,
            |_, _| {},
            &start,
            None,
        )
    };
    match run_fixed(257, Method::Hybrid) {
        Err(Failure::Stopped) => (),
        Err(e) => return Err(format!("unexpected cancellation failure {e:?}").into()),
        Ok(result) => {
            return Err(format!(
                "missing cancellation: {:?}, started {} encoded {}",
                result.fallback,
                c.starts.get(),
                c.encoded.get()
            )
            .into());
        }
    }
    assert_eq!(c.drops.get(), 1);
    stop.store(false, Ordering::Release);
    let retry = run_fixed(257, Method::Semantic)?;
    assert_eq!(retry.rows.len(), 2);
    assert_eq!(retry.rows[0].work, ids[258]);
    // One blue vote out of 257 must not count as an entire 128-row batch.
    let blue = retry.rows[1]
        .semantic
        .as_ref()
        .ok_or("missing evidence")?
        .score;
    assert!((blue - 1. / (256_f64.powi(2) + 1.).sqrt()).abs() < 1e-7);
    assert_eq!(c.encoded.get(), 259);
    let mut cache_hits = 0;
    for n in [127, 128, 129, 256, 257] {
        for method in [Method::Hybrid, Method::Semantic] {
            let out = run_fixed(n, method)?;
            assert!(out.model.is_some() && out.fallback.is_none());
            assert_eq!(out.reused, ids.len() - n);
            assert_eq!(out.rows.len(), ids.len() - n);
            let unique = out
                .rows
                .iter()
                .map(|r| r.work)
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(unique.len(), out.rows.len());
            assert!(ids[n..].iter().all(|id| unique.contains(id)));
            cache_hits += out.reused;
        }
    }
    // No weights are installed. Even the real factory must be unnecessary.
    assert!(
        run(
            &path,
            &plan(129, Method::Semantic),
            &ids,
            &stop,
            |_, _| {},
            None
        )?
        .model
        .is_some()
    );
    assert_eq!(
        (c.starts.get(), c.drops.get(), c.encoded.get()),
        (2, 2, 259)
    );
    reused_worker_obeys_deadline_and_runtime_profile()?;
    println!(
        "\nPERF_Q04 {}",
        serde_json::json!({
            "model_starts": c.starts.get(), "worker_drops": c.drops.get(), "vectors_encoded":c.encoded.get(),
            "retries":1, "cache_hits":cache_hits
        })
    );
    Ok(())
}
