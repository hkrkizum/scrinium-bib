use reference_domain::research::{Assessment, Decision, ProjectSpec, ReportId};
use reference_domain::{CitationKey, citation_id};

#[test]
fn a_reviewed_report_requires_a_persisted_identity() -> Result<(), &'static str> {
    let source = CitationKey::new(citation_id([7; 16])).ok_or("fixture")?;
    assert_eq!(ReportId::of(&source), None);
    let saved = source.with_token([9; 16]);
    let report = ReportId::of(&saved).ok_or("public ID")?;
    assert_eq!(report.citation_id(), citation_id([9; 16]));
    assert_eq!(
        ReportId::of(&saved.with_label(Some("new".into()))),
        Some(report)
    );
    Ok(())
}

#[test]
fn screening_keeps_the_reason_and_rejects_empty_exclusions() -> Result<(), &'static str> {
    assert!(Assessment::new(Decision::Exclude, "   \t ").is_none());
    assert!(Assessment::new(Decision::Include, "").is_some());
    assert!(Assessment::new(Decision::Hold, "not retrieved").is_some());
    assert!(Assessment::new(Decision::Hold, "bad\0text").is_none());
    let rejected = Assessment::new(Decision::Exclude, "  Age outside range \n ").ok_or("reason")?;
    assert_eq!(rejected.note(), "Age outside range");
    assert_eq!(rejected.decision(), Decision::Exclude);
    Ok(())
}

#[test]
fn a_project_needs_a_visible_single_line_name() -> Result<(), &'static str> {
    assert!(ProjectSpec::new("  ", "purpose").is_none());
    assert!(ProjectSpec::new("A\nB", "").is_none());
    assert!(ProjectSpec::new("A", "nul\0").is_none());
    let spec = ProjectSpec::new("  \u{7761}\u{7720}  ", "keywords\nquestions").ok_or("Japanese")?;
    assert_eq!(spec.name(), "\u{7761}\u{7720}");
    assert_eq!(spec.objective(), "keywords\nquestions");
    Ok(())
}
