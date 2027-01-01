//! Disposable vector generations must be isolated from all library content.
use reference_storage::{
    SqliteStore,
    vectors::{Cache, Status},
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};

type Test = Result<(), Box<dyn std::error::Error>>;

fn sidecar(library: &Path) -> PathBuf {
    let mut name = library.as_os_str().to_owned();
    name.push(".vectors.sqlite3");
    PathBuf::from(name)
}

#[test]
fn at06_interrupted_build_resumes_and_switches_only_after_verification() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library.sqlite3");
    let db = SqliteStore::open(&file)?;
    let before = fs::read(&file)?;
    assert_eq!(Cache::probe(&file)?, Status::Absent);
    assert!(!sidecar(&file).exists());
    let mut cache = Cache::open(&file)?;
    assert_eq!(Cache::probe(&file)?, Status::Disabled { marker: None });
    assert_eq!(cache.active()?, None);
    cache.put("old", "a", "v1", &[0.5, -0.3])?;
    cache.activate("old", "small", &[("a".into(), "v1".into())])?;
    cache.put("new", "a", "v1", &[0.1, 0.2, 0.3])?;
    drop(cache);
    let mut cache = Cache::open(&file)?;
    let expected = [("a".into(), "v1".into()), ("b".into(), "v2".into())];
    cache.put("new", "b", "v1", &[0.1, 0.4, 0.5])?;
    assert!(cache.activate("new", "base", &expected).is_err());
    assert_eq!(cache.active()?.as_deref(), Some("small"));
    assert_eq!(cache.active_generation()?.as_deref(), Some("old"));
    assert_eq!(cache.get("old", "a", "v1", 2)?, Some(vec![0.5, -0.3]));
    assert_eq!(cache.get("new", "a", "v1", 3)?, Some(vec![0.1, 0.2, 0.3]));
    assert_eq!(cache.get("new", "a", "v1", 2)?, None);
    assert_eq!(cache.get("new", "b", "v2", 3)?, None);
    cache.put("new", "b", "v2", &[0.1, 0.2, 0.5])?;
    cache.activate("new", "base", &expected)?;
    assert_eq!(Cache::open(&file)?.active()?.as_deref(), Some("base"));
    assert!(cache.discard("new").is_err());
    cache.discard("old")?;
    assert_eq!(cache.get("old", "a", "v1", 2)?, None);
    cache.disable()?;
    assert_eq!(cache.active()?, None);
    assert_eq!(cache.active_generation()?, None);
    assert!(cache.get("new", "b", "v2", 3)?.is_some());
    cache.clear()?;
    assert_eq!(cache.get("new", "b", "v2", 3)?, None);
    assert_eq!(fs::read(&file)?, before);
    drop(db);
    Ok(())
}

#[test]
fn malformed_values_cannot_publish_or_displace_good_vectors() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    SqliteStore::open(&file)?;
    let mut cache = Cache::open(&file)?;
    cache.activate("old", "empty", &[])?;
    cache.put("gen", "a", "v1", &[1., 0.])?;
    for vector in [
        &[][..],
        &[0., 0.],
        &[1., f32::NAN],
        &[f32::INFINITY, 0.],
        &[1.],
    ] {
        assert!(cache.put("gen", "a", "v1", vector).is_err());
    }
    assert_eq!(cache.get("gen", "a", "v1", 2)?, Some(vec![1., 0.]));
    let db = Connection::open(sidecar(&file))?;
    db.execute("UPDATE vectors SET data=zeroblob(8)", [])?;
    assert_eq!(cache.get("gen", "a", "v1", 2)?, None);
    assert!(
        cache
            .activate("gen", "next", &[("a".into(), "v1".into())])
            .is_err()
    );
    assert_eq!(cache.active()?.as_deref(), Some("empty"));
    cache.put("gen", "a", "v1", &[0., 1.])?;
    cache.activate("gen", "next", &[("a".into(), "v1".into())])?;
    cache.clear()?;
    assert_eq!(cache.active()?, None);
    assert_eq!(cache.get("gen", "a", "v1", 2)?, None);
    Ok(())
}

#[test]
fn restored_library_ignores_prior_profiles_even_in_the_same_location() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    let snapshot = dir.path().join("snapshot");
    let db = SqliteStore::open(&file)?;
    let mut cache = Cache::open(&file)?;
    cache.put("gen", "a", "v1", &[1.])?;
    cache.activate("gen", "profile", &[])?;
    db.automatic_backup(&snapshot)?;
    drop(db);
    drop(cache);
    let recovered = SqliteStore::restore_from(snapshot, dir.path().join("restored"))?;
    assert_eq!(Cache::probe(&recovered.database)?, Status::Absent);
    fs::rename(&file, dir.path().join("previous"))?;
    fs::rename(&recovered.database, &file)?;
    let cache = Cache::open(&file)?;
    assert_eq!(cache.active()?, None);
    assert_eq!(cache.get("gen", "a", "v1", 1)?, None);
    Ok(())
}

#[test]
fn unrelated_files_and_modified_schemas_are_never_repurposed() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    assert!(Cache::open(&file).is_err());
    SqliteStore::open(&file)?;
    let path = sidecar(&file);
    fs::write(&path, [])?;
    assert!(Cache::open(&file).is_err());
    assert_eq!(fs::metadata(&path)?.len(), 0);
    SqliteStore::open(&path)?;
    let before = fs::read(&path)?;
    assert!(Cache::open(&file).is_err());
    assert_eq!(fs::read(&path)?, before);
    fs::rename(&path, dir.path().join("other"))?;
    Cache::open(&file)?;
    Connection::open(&path)?.execute(
        "CREATE TRIGGER extra BEFORE DELETE ON vectors BEGIN SELECT 1; END",
        [],
    )?;
    assert!(Cache::open(&file).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn existing_symlinks_are_not_followed() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    SqliteStore::open(&file)?;
    let target = dir.path().join("empty");
    fs::write(&target, [])?;
    std::os::unix::fs::symlink(&target, sidecar(&file))?;
    assert!(Cache::probe(&file).is_err());
    assert!(Cache::open(&file).is_err());
    assert_eq!(fs::metadata(&target)?.len(), 0);
    Ok(())
}

#[test]
fn active_reader_does_not_observe_cancelled_or_partial_replacements() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    SqliteStore::open(&file)?;
    let mut build = Cache::open(&file)?;
    let viewer = Cache::open(&file)?;
    build.put("e5", "title", "a", &[1., 0.])?;
    build.activate("e5", "profile", &[("title".into(), "a".into())])?;
    build.put("e5", "title", "b", &[0., 1.])?;
    assert_eq!(viewer.get("e5", "title", "a", 2)?, Some(vec![1., 0.]));
    let conflicting = [("title".into(), "a".into()), ("title".into(), "b".into())];
    assert!(build.activate("e5", "incorrect", &conflicting).is_err());
    build.put("large", "title", "a", &[1., 0., 1., 1.])?;
    build.discard("large")?;
    assert_eq!(viewer.active()?.as_deref(), Some("profile"));
    assert_eq!(viewer.get("large", "title", "a", 4)?, None);
    assert!(build.activate("large", "large", &conflicting[..1]).is_err());
    assert_eq!(viewer.active_generation()?.as_deref(), Some("e5"));
    Ok(())
}

#[test]
fn probing_separates_absent_disabled_active_and_unreadable_without_writing() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    SqliteStore::open(&file)?;
    let path = sidecar(&file);
    assert_eq!(Cache::probe(&file)?, Status::Absent);
    assert!(!path.exists());
    fs::write(&path, b"other data")?;
    assert!(Cache::probe(&file).is_err());
    assert!(Cache::open(&file).is_err());
    assert_eq!(fs::read(&path)?, b"other data");
    fs::rename(&path, dir.path().join("other"))?;
    let mut cache = Cache::open(&file)?;
    assert_eq!(Cache::probe(&file)?, Status::Disabled { marker: None });
    cache.activate("v1", "model", &[])?;
    assert_eq!(
        Cache::probe(&file)?,
        Status::Active {
            generation: "v1".into(),
            profile: "model".into(),
        }
    );
    cache.disable()?;
    let previous = Cache::probe(&file)?;
    assert!(matches!(previous, Status::Disabled { marker: Some(_) }));
    cache.clear()?;
    assert_ne!(Cache::probe(&file)?, previous);
    Ok(())
}

#[test]
fn batches_keep_order_and_rollback_on_wrong_dimension_or_selection() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    SqliteStore::open(&path)?;
    let mut cache = Cache::open(&path)?;
    let a = ("a", "v1", &[1., 0.][..]);
    let b = ("b", "v2", &[0., 1.][..]);
    assert!(cache.put_batch("new", &[a, ("bad", "v", &[1.])]).is_err());
    assert!(cache.get("new", "a", "v1", 2)?.is_none());
    assert!(cache.put_batch("new", &[a; 129]).is_err());
    cache.put_batch("new", &[a, b])?;
    let keys = [
        ("b".into(), "v2".into()),
        ("a".into(), "stale".into()),
        ("a".into(), "v1".into()),
    ];
    assert_eq!(
        cache.get_batch("new", &keys, 2)?,
        [Some(vec![0., 1.]), None, Some(vec![1., 0.])]
    );
    Cache::open(&path)?.clear()?;
    assert!(cache.put_batch("new", &[a, b]).is_err());
    assert!(cache.get("new", "a", "v1", 2)?.is_none());
    Ok(())
}

#[test]
#[ignore = "manual timing of the local vector sidecar"]
fn measure_vector_checkpoints() -> Test {
    use std::time::Instant;
    let inputs: Vec<_> = (0..10_000)
        .map(|i| (format!("search:{i}"), format!("stamp:{i}")))
        .collect();
    let embedding = vec![1. / 384f32.sqrt(); 384];
    for size in [1, 4, 16, 64] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        SqliteStore::open(&path)?;
        let mut cache = Cache::open(&path)?;
        let start = Instant::now();
        for chunk in inputs.chunks(size) {
            let entries: Vec<_> = chunk
                .iter()
                .map(|(k, f)| (k.as_str(), f.as_str(), embedding.as_slice()))
                .collect();
            cache.put_batch("model", &entries)?;
        }
        let write_ms = start.elapsed().as_millis();
        let start = Instant::now();
        let mut n = 0;
        for chunk in inputs.chunks(size) {
            n += cache
                .get_batch("model", chunk, 384)?
                .into_iter()
                .flatten()
                .filter(|v| v == &embedding)
                .count();
        }
        assert_eq!(n, inputs.len());
        eprintln!(
            "n={n} batch={size} write_ms={write_ms} read_ms={}",
            start.elapsed().as_millis()
        );
    }
    Ok(())
}

#[test]
fn every_destructive_operation_rejects_older_connections_including_aba() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    SqliteStore::open(&path)?;
    let mut settings = Cache::open(&path)?;
    settings.activate("small", "one", &[])?;
    let mut stale = Cache::open(&path)?;
    settings.put("small", "paper", "stamp", &[1.])?;
    settings.activate("large", "two", &[])?;
    assert!(stale.disable().is_err());
    assert!(stale.clear().is_err());
    assert!(stale.discard("small").is_err());
    assert_eq!(settings.active()?.as_deref(), Some("two"));
    settings.activate("small", "one", &[])?;
    assert!(stale.clear().is_err());
    assert!(stale.activate("other", "three", &[]).is_err());
    assert_eq!(settings.get("small", "paper", "stamp", 1)?, Some(vec![1.]));
    Ok(())
}

#[test]
fn settings_review_survives_v1_upgrade_but_never_a_switch_or_restored_library() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("db");
    let other = dir.path().join("other");
    SqliteStore::open(&path)?;
    SqliteStore::open(&other)?;
    let (_, initial) = Cache::review(&path)?;
    assert!(!Cache::open(&other)?.matches(&initial));
    let mut first = Cache::open(&path)?;
    assert!(first.matches(&initial));
    first.activate("small", "single", &[])?;
    drop(first);
    let legacy = Connection::open(sidecar(&path))?;
    legacy.execute_batch("DROP TABLE control; PRAGMA user_version=1")?;
    let (_, old) = Cache::review(&path)?;
    assert_eq!(
        legacy.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))?,
        1
    );
    let mut handle = Cache::open(&path)?;
    assert!(handle.matches(&old));
    handle.activate("small", "same-space-updated-options", &[])?;
    assert!(!Cache::open(&path)?.matches(&old));
    assert!(!Cache::open(&path)?.matches(&initial));
    Ok(())
}

#[test]
fn maintenance_keeps_active_fingerprints_and_resumable_builds() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    SqliteStore::open(&file)?;
    let mut cache = Cache::open(&file)?;
    cache.activate("current", "active", &[])?;
    for i in 0..100 {
        cache.put("current", "search:paper:1", &i.to_string(), &[1., -0.5])?;
    }
    cache.put("staged", "search:paper:1", "1", &[1.])?;
    let keys = [("search:paper:1".to_string(), "99".to_string())];
    let usage = Cache::usage(&file, &Cache::review(&file)?.1)?;
    assert_eq!((usage.active, usage.active_bytes), (100, 800));
    assert_eq!((usage.retained, usage.retained_bytes), (1, 4));
    assert_eq!(usage.retained_generation("staged"), Some((1, 4)));
    assert_eq!(usage.retained_generation("current"), None);
    let plan = cache.inspect(&keys)?;
    assert_eq!((plan.count(), plan.bytes()), (99, 792));
    let mut other = Cache::open(&file)?;
    cache.prune(&plan)?;
    assert!(other.prune(&plan).is_err());
    assert_eq!(cache.inspect(&keys)?.count(), 0);
    assert_eq!(
        cache.get("current", "search:paper:1", "99", 2)?,
        Some(vec![1., -0.5])
    );
    assert_eq!(
        cache.get("staged", "search:paper:1", "1", 1)?,
        Some(vec![1.])
    );
    cache.activate("staged", "next", &[])?;
    assert!(cache.prune(&plan).is_err());
    Ok(())
}

#[test]
fn unfinished_work_survives_restart_and_an_older_worker_cannot_acknowledge_it() -> Test {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("library");
    SqliteStore::open(&file)?;
    let mut cache = Cache::open(&file)?;
    cache.activate("current", "active", &[])?;
    let first = cache.begin_update()?;
    assert!(!first.resume_required());
    drop(cache);
    let usage = || Cache::usage(&file, &Cache::review(&file)?.1);
    assert!(usage()?.pending);
    let mut cache = Cache::open(&file)?;
    let next = cache.begin_update()?;
    assert!(next.resume_required());
    cache.end_update(&first, None)?;
    assert!(usage()?.pending);
    cache.end_update(&next, Some("database"))?;
    assert!(usage()?.pending);
    assert_eq!(usage()?.failure, "database");
    let final_attempt = cache.begin_update()?;
    cache.end_update(&final_attempt, None)?;
    assert!(!usage()?.pending);
    assert_eq!(usage()?.failure, "");
    cache.begin_update()?;
    cache.disable()?;
    assert!(!usage()?.pending);
    Ok(())
}
