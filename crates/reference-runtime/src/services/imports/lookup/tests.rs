use super::*;

type Test = std::result::Result<(), Box<dyn std::error::Error>>;

const RIS: &str =
    "TY  - JOUR\nTI  - Public study\nDO  - 10.1234/A.B(1)/x\nAU  - Doe, Jane\nPY  - 2024\nER  -\n";
const NBIB: &str =
    "PMID- 123456\nTI  - Public study\nDP  - 2024\nFAU - Doe, Jane\nAID - 10.1234/A.B(1)/x [doi]\n";

#[test]
fn destination_and_normalized_identifier_are_known_before_contact() -> Test {
    for raw in [
        "doi:10.1234/A.B(1)/x",
        "https://doi.org/10.1234/a.B(1)/x",
        "10.1234/a.b(1)/x",
    ] {
        let lookup = Lookup::parse(raw).ok_or("missing DOI")?;
        assert_eq!(lookup.source(), "Crossref");
        assert_eq!(lookup.host(), "api.crossref.org");
        assert_eq!(lookup.value(), "10.1234/a.b(1)/x");
        assert_eq!(lookup.format(), Format::Ris);
        let url = lookup.url()?;
        assert_eq!(url.host_str(), Some(lookup.host()));
        assert_eq!(
            url.as_str(),
            "https://api.crossref.org/works/10.1234/a.b(1)/x/transform/application/x-research-info-systems"
        );
    }
    for raw in [
        "123456",
        "PMID: 123456",
        "https://pubmed.ncbi.nlm.nih.gov/123456/",
    ] {
        let lookup = Lookup::parse(raw).ok_or("missing PMID")?;
        assert_eq!(lookup.source(), "PubMed");
        assert_eq!(lookup.host(), "eutils.ncbi.nlm.nih.gov");
        assert_eq!(lookup.value(), "123456");
        assert_eq!(lookup.format(), Format::Nbib);
        let url = lookup.url()?;
        assert_eq!(url.host_str(), Some(lookup.host()));
        assert_eq!(
            url.as_str(),
            "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi?db=pubmed&id=123456&rettype=medline&retmode=text"
        );
    }
    Ok(())
}

#[test]
fn arbitrary_urls_private_text_and_multi_record_requests_cannot_be_sent() {
    for input in [
        "",
        "0",
        "0012",
        "1,2",
        "42&other=private",
        "12345678901234567890",
        "pmid:12 34",
        "10.123/short",
        "10.12345/",
        "10.1234/a b",
        "10.1234/../secret",
        "10.1234/./private",
        "10.1234/a?token=private",
        "10.1234/a#private",
        "10.1234/%2e%2e",
        "10.1234/x\\private",
        "https://example.com/10.1234/abc",
        "https://doi.org/123456",
        "PMID:10.1234/sample",
        "https://pubmed.ncbi.nlm.nih.gov/123/?private",
        "10.1234/a\nb",
        "file:///private",
    ] {
        assert!(Lookup::parse(input).is_none(), "{input}");
    }
    assert!(Lookup::parse(&format!("10.1234/{}", "a".repeat(1024))).is_none());
}

#[test]
fn network_errors_are_bounded_and_messages_do_not_leak_the_response() -> Test {
    assert_eq!(body(200, b"ok".as_slice())?, b"ok");
    assert_eq!(body(302, b"PRIVATE".as_slice()), Err("lookup-error"));
    assert_eq!(body(404, b"PRIVATE".as_slice()), Err("lookup-not-found"));
    assert_eq!(body(429, b"PRIVATE".as_slice()), Err("lookup-later"));
    assert_eq!(body(500, b"PRIVATE".as_slice()), Err("lookup-error"));
    assert_eq!(body(200, std::io::repeat(b'x')), Err("lookup-invalid"));
    assert!(body(200, vec![b'x'; MAX_BYTES].as_slice()).is_ok());
    Ok(())
}

#[test]
fn exactly_one_matching_record_is_required_before_comparing_the_library() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    drop(reference_storage::SqliteStore::open(&db)?);
    let doi = Lookup::parse("10.1234/A.B(1)/x").ok_or("DOI")?;
    let pmid = Lookup::parse("123456").ok_or("PMID")?;
    for (query, bad) in [
        (&doi, "<html>PRIVATE</html>".to_owned()),
        (&doi, RIS.replace("A.B(1)/x", "private")),
        (&doi, RIS.replace("Public study", "")),
        (&doi, RIS.replace("ER  -", "")),
        (&doi, RIS.replace("ER  -", "DO  - 10.1234/other\nER  -")),
        (&doi, RIS.repeat(2)),
        (&doi, NBIB.to_owned()),
        (&pmid, NBIB.replace("123456", "999999")),
        (&pmid, NBIB.repeat(2)),
    ] {
        assert!(matches!(
            query.preview(&db, "", |_| Ok(bad.into_bytes())),
            Err("lookup-invalid")
        ));
    }
    assert!(matches!(
        doi.preview(&db, "", |_| Ok(vec![b'x'; MAX_BYTES + 1])),
        Err("lookup-invalid")
    ));
    assert!(transfer::history(&db)?.is_empty());
    Ok(())
}

#[test]
fn fixed_responses_use_import_preview_and_only_explicit_confirmation_writes() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    drop(reference_storage::SqliteStore::open(&db)?);
    let doi = Lookup::parse("10.1234/a.b(1)/x").ok_or("DOI")?;
    let pmid = Lookup::parse("123456").ok_or("PMID")?;
    let plan = doi.preview(&db, "", |url| {
        assert_eq!(url, doi.url()?);
        Ok(RIS.as_bytes().to_vec())
    })?;
    assert!(transfer::history(&db)?.is_empty());
    assert_eq!(plan.rows().len(), 1);
    assert_eq!(
        plan.row(0).ok_or("missing DOI record")?.status,
        transfer::Status::New
    );
    let request = super::super::Request::approved(
        std::sync::Arc::new(plan),
        vec![transfer::Action::Insert],
        Default::default(),
        false,
    )
    .ok_or("approval")?;
    let reply = request.run(
        &db,
        &std::sync::atomic::AtomicBool::new(false),
        async_channel::bounded(1).0,
    )?;
    assert!(matches!(reply,super::super::Reply::Completed(summary) if summary.added==1));
    let repeated = doi.preview(&db, "", |_| Ok(RIS.as_bytes().to_vec()))?;
    assert_eq!(
        repeated.row(0).ok_or("missing repeat")?.status,
        transfer::Status::Existing
    );
    let linked = pmid.preview(&db, "", |_| Ok(NBIB.as_bytes().to_vec()))?;
    assert_eq!(
        linked
            .row(0)
            .ok_or("missing PMID record")?
            .record
            .work
            .pmid
            .as_deref(),
        Some("123456")
    );
    assert!(
        linked
            .row(0)
            .ok_or("missing PMID record")?
            .existing
            .is_some()
    );
    assert!(
        !linked
            .row(0)
            .ok_or("missing PMID record")?
            .fill_blanks()
            .is_empty()
    );
    assert_eq!(transfer::history(&db)?.len(), 1);
    Ok(())
}

#[test]
fn opt_in_live_lookup_checks_public_identifiers_only() -> Test {
    if std::env::var("SCRINIUM_TEST_LOOKUP").as_deref() != Ok("1") {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    drop(reference_storage::SqliteStore::open(&db)?);
    for input in ["10.1038/171737a0", "13054692"] {
        let request = Lookup::parse(input).ok_or("public example")?;
        let plan = request.fetch(&db, "")?;
        assert_eq!(plan.rows().len(), 1);
        assert_eq!(
            plan.row(0).ok_or("missing DOI record")?.record.work.year,
            Some(1953)
        );
        assert_eq!(
            plan.row(0)
                .ok_or("missing DOI record")?
                .record
                .work
                .container_title
                .as_deref(),
            Some("Nature")
        );
        assert_eq!(
            plan.row(0)
                .ok_or("missing DOI record")?
                .record
                .work
                .authors
                .len(),
            2
        );
    }
    assert!(transfer::history(&db)?.is_empty());
    Ok(())
}
