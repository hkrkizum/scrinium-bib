use super::model::*;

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
    let mut worker = Worker::start(&model, &stop)?;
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
    assert!(run(&path, &job, &ids, &stop, |_, _| {}).is_err());
    job.method = Method::Hybrid;
    let out = run(&path, &job, &ids, &stop, |_, _| {})?;
    assert_eq!(out.rows.len(), 1);
    assert!(out.fallback.is_some());
    job.method = Method::Keywords;
    for term in ["https://doi.org/10.1234/test.1", "PMID:0041", "item1"] {
        job.term = term.into();
        let result = run(&path, &job, &ids, &stop, |_, _| {})?;
        assert_eq!(result.rows[0].work, ids[1]);
        assert!(result.rows[0].direct);
        assert!(
            run(&path, &job, &ids[..1], &stop, |_, _| {})?
                .rows
                .iter()
                .all(|r| r.work == ids[0])
        );
    }
    assert!(!Cache::exists(&path));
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
        run(&path, &job, &ids[..1], &stop, |_, _| {})?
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
    let interrupted = install(&path, &m, &ids, false, &stop, |n, _| {
        if n == 1 {
            stop.store(true, std::sync::atomic::Ordering::Release)
        }
    });
    assert!(interrupted.is_err());
    assert!(active(&path)?.is_none());
    stop.store(false, std::sync::atomic::Ordering::Release);
    let ready = install(&path, &m, &ids, false, &stop, |_, _| {})?;
    assert_eq!(ready.reused, 1);
    assert_eq!(active(&path)?.ok_or("not active")?.dimension, 5);
    let mut job = Plan {
        method: Method::Semantic,
        term: "\u{7761}\u{7720}".into(),
        source: Corpus::Brief,
        seeds: vec![],
    };
    let result = run(&path, &job, &ids[..3], &stop, |_, _| {})?;
    assert_eq!(result.rows[0].work, ids[1]);
    assert!(result.rows.iter().all(|row| row.work != ids[3]));
    assert_eq!(result.reused, 3);
    job.method = Method::Hybrid;
    job.seeds = vec![ids[0]];
    job.term.clear();
    let result = run(&path, &job, &ids[..3], &stop, |_, _| {})?;
    assert_eq!(result.rows[0].work, ids[2]);
    assert!(
        result
            .rows
            .iter()
            .all(|row| row.work != ids[0] && row.work != ids[3])
    );
    let mut invalid = m.clone();
    invalid.dimension = 6;
    assert!(install(&path, &invalid, &ids, false, &stop, |_, _| {}).is_err());
    assert_eq!(active(&path)?.ok_or("lost prior model")?.dimension, 5);
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn switch_real_dimensions_and_find_the_correct_pdf_page_when_requested() -> Test {
    let (Some(small), Some(base), Some(local)) = (
        std::env::var_os("SCRINIUM_TEST_E5"),
        std::env::var_os("SCRINIUM_TEST_BASE"),
        std::env::var_os("SCRINIUM_TEST_CUSTOM"),
    ) else {
        return Ok(());
    };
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
    for (i, root, dim) in [(0, small, 384), (3, base, 768), (4, local, 5)] {
        let model = Model::load(i, Path::new(&root), 1, 2)?;
        let result = install(&path, &model, &ids, true, &stop, |_, _| {})?;
        assert_eq!((result.total, result.reused), (6, 0));
        assert_eq!(active(&path)?.ok_or("inactive")?.dimension, dim);
        let job = Plan {
            method: Method::Hybrid,
            term: "exercise".into(),
            source: Corpus::Pages,
            seeds: vec![],
        };
        let out = run(&path, &job, &ids, &stop, |_, _| {})?;
        assert_eq!(out.reused, 2);
        assert!(out.fallback.is_none());
        assert_eq!(out.rows.len(), 1);
        let hit = out.rows[0].page.as_ref().ok_or("missing page")?;
        assert_eq!((hit.page, hit.range.clone()), (2, 3..19));
        assert_eq!(hit.quote, "exercise running");
    }
    std::fs::write(pdf, b"%PDF-1.5\nreplaced\n%%EOF")?;
    let job = Plan {
        method: Method::Keywords,
        term: "exercise".into(),
        source: Corpus::Pages,
        seeds: vec![],
    };
    assert!(run(&path, &job, &ids, &stop, |_, _| {})?.rows.is_empty());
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
    assert!(!reference_storage::vectors::Cache::exists(&path));
    Ok(())
}
