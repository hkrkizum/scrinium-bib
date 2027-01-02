use reference_application::transfer::{
    ImportedRecord, Status,
    matching::{Catalog, Seen, candidate},
};
use reference_domain::{
    CitationKey, Reference, ReferenceId, ReferenceKind, identity::Identity, transfer::Source,
};

#[derive(Default)]
struct Fixture {
    rows: Vec<Reference>,
    origin: Option<Source>,
}

type Test<T> = Result<T, &'static str>;

impl Catalog for Fixture {
    type Error = &'static str;
    fn source(&self) -> Test<Source> {
        Ok(self.origin.unwrap_or(Source::Unseen))
    }
    fn identifiers(&self, _: &Identity) -> Test<Vec<ReferenceId>> {
        Ok(self.rows.iter().map(|r| r.id).collect())
    }
    fn titles(&self, _: &str, _: Option<i32>) -> Test<Vec<ReferenceId>> {
        Ok(Vec::new())
    }
    fn load(&self, id: ReferenceId) -> Test<Option<Reference>> {
        Ok(self.rows.iter().find(|r| r.id == id).cloned())
    }
    fn trashed(&self, id: ReferenceId) -> Test<bool> {
        Ok(id.0 == 1)
    }
    fn survivor(&self, id: ReferenceId) -> Test<Option<(ReferenceId, i64)>> {
        Ok((id.0 == 1).then_some((ReferenceId(2), 42)))
    }
    fn competing(&self, _: &Identity, _: ReferenceId, _: ReferenceId) -> Test<bool> {
        Ok(self.rows.len() > 2)
    }
    fn reserved(&self, key: &str) -> Test<bool> {
        Ok(key == "Taken")
    }
}

fn row(id: &str, doi: &str) -> ImportedRecord {
    let mut row = ImportedRecord::new(id, ReferenceKind::Report);
    row.source_id = Some(id.into());
    row.work.title = id.into();
    row.work.doi = Some(doi.into());
    row
}

#[test]
fn a_merge_redirect_needs_a_source_link_and_a_unique_identifier() -> Test<()> {
    let incoming = row("A", "10.1234/abc");
    let reference = |id| -> Test<Reference> {
        Ok(Reference {
            id: ReferenceId(id),
            citation_key: CitationKey::new(format!("Key{id}")).ok_or("invalid key")?,
            bibliography: incoming.work.clone(),
        })
    };
    let mut db = Fixture {
        rows: vec![reference(1)?, reference(2)?],
        origin: None,
    };
    let lookup = |db: &Fixture| candidate(db, &incoming.work);
    for _ in 0..2 {
        let ambiguous = lookup(&db)?;
        assert_eq!(ambiguous.status, Status::Ambiguous);
        assert!(ambiguous.existing.is_none() && !ambiguous.verified);
        db.rows.reverse();
    }
    db.origin = Some(Source::Linked(ReferenceId(1), false));
    let merged = lookup(&db)?;
    assert_eq!(merged.status, Status::Merged);
    assert_eq!(merged.merged, Some(("Key1".into(), 42)));
    assert!(merged.verified);
    db.rows.push(reference(3)?);
    assert!(!lookup(&db)?.verified);
    Ok(())
}

#[test]
fn reserve_later_requested_keys_and_flag_the_first_row_of_a_conflict() -> Test<()> {
    let mut a = row("A", "10.1234/abc");
    let mut b = row("B", "10.1234/ABC");
    a.work.pmid = Some("01".into());
    b.work.pmid = Some("02".into());
    b.key = Some("ref123456789012".into());
    let mut seen = Seen::in_file(&[a.clone(), b.clone()]);
    let first = seen
        .compare(&Fixture::default(), &a, "123456789012", "")?
        .ok_or("missing proposal")?;
    assert_eq!(first.status, Status::Ambiguous);
    assert_eq!(first.key, "ref123456789012-2");
    let second = seen
        .compare(&Fixture::default(), &b, "123456789013", "")?
        .ok_or("missing proposal")?;
    assert_eq!(second.key, "ref123456789012");
    Ok(())
}
