use super::*;
use reference_application::ReferenceStore;
use std::fs;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn fixture(path: &Path) -> Test<ReferenceId> {
    let work = crate::services::samples::samples(Some(0))?.remove(0);
    let mut store = SqliteStore::open(path)?;
    let id = store
        .insert(&work.citation_key, &work.bibliography)?
        .ok_or("seed")?;
    let source = path.with_extension("pdf");
    fs::write(&source, b"%PDF-1.7 original")?;
    store.attach(id, source, AttachmentRole::Main, AttachmentMode::External)?;
    Ok(id)
}

#[test]
fn picker_and_replacement_are_bound_to_the_displayed_selection_and_session() -> Test {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("original.sqlite");
    let id = fixture(&path)?;
    let other = tmp.path().join("copy.sqlite");
    fs::copy(&path, &other)?;
    let new = tmp.path().join("new.pdf");
    fs::write(&new, b"%PDF-1.7 replacement")?;
    let notifications = crate::config::changes::subscribe(&path);
    let session = Session::default();
    let here = |action| session.execute(&path, Some(id), action);
    let item = here(Action::Load)
        .map_err(|_| "load")?
        .items
        .ok_or("empty")?
        .remove(0);
    let relink = || Action::Relink(item.clone(), new.clone());
    let review = here(relink())
        .map_err(|_| "review")?
        .relink
        .ok_or("no confirmation")?;
    let approve = || Action::Replace(review.clone());
    assert!(session.execute(&other, Some(id), approve()).is_err());
    assert!(session.execute(&other, Some(id), relink()).is_err());
    assert!(
        session
            .execute(&path, Some(ReferenceId(id.0 + 1)), approve())
            .is_err()
    );
    let other_session = Session::default();
    let elsewhere = |action| other_session.execute(&path, Some(id), action);
    assert!(elsewhere(Action::Load).is_ok());
    assert!(elsewhere(relink()).is_err());
    assert!(elsewhere(approve()).is_err());
    assert!(elsewhere(Action::Refresh(item.clone())).is_err());
    assert!(elsewhere(Action::Remove(item.clone())).is_err());
    assert!(notifications.take().attachments.is_empty());
    assert_eq!(
        SqliteStore::preview_attachments(&other, id)?[0].path,
        item.path
    );
    assert!(here(approve()).is_ok_and(|result| result.changed));
    assert_eq!(SqliteStore::preview_attachments(&path, id)?[0].path, new);
    assert!(notifications.take().attachments.contains(&id));
    Ok(())
}

#[test]
fn changing_database_during_picker_rejects_attachment_changes_without_notifications() -> Test {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("original.sqlite");
    let id = fixture(&path)?;
    let session = Session::default();
    let here = |action| session.execute(&path, Some(id), action);
    let notifications = crate::config::changes::subscribe(&path);
    let item = here(Action::Load)
        .map_err(|_| "load")?
        .items
        .ok_or("empty")?
        .remove(0);
    let new = tmp.path().join("new.pdf");
    fs::write(&new, b"%PDF-1.7 replacement")?;
    let relink = || Action::Relink(item.clone(), new.clone());
    let review = here(relink())
        .map_err(|_| "review")?
        .relink
        .ok_or("no confirmation")?;
    let old = path.with_extension("old");
    fs::rename(&path, &old)?;
    fs::copy(&old, &path)?;
    let original = fs::read(&path)?;
    assert!(here(Action::Replace(review)).is_err());
    assert!(here(relink()).is_err());
    assert!(here(Action::Refresh(item.clone())).is_err());
    assert!(here(Action::Remove(item)).is_err());
    assert!(here(Action::AttachPdf(new)).is_err());
    assert!(notifications.take().attachments.is_empty());
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}
