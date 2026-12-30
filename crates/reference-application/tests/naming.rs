use reference_application::{Library, ReferenceStore, RegistrationError, naming::register};
use reference_domain::{Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};

#[test]
fn registration_retries_generated_keys_only_on_conflict() -> Result<(), Box<dyn std::error::Error>>
{
    struct Reservations<'a>(&'a mut Vec<String>);

    impl ReferenceStore for Reservations<'_> {
        type Error = std::io::Error;

        fn insert(
            &mut self,
            key: &CitationKey,
            _work: &Bibliography,
        ) -> Result<Option<ReferenceId>, Self::Error> {
            self.0.push(key.as_str().to_owned());
            match key.as_str() {
                "Group" | "Group-2" => Ok(None),
                "Group-3" => Ok(Some(ReferenceId(42))),
                _ => Err(std::io::Error::other("insert failed")),
            }
        }

        fn list(&self) -> Result<Vec<Reference>, Self::Error> {
            Err(std::io::Error::other("registration must use atomic insert"))
        }
    }

    let mut attempts = Vec::new();
    let mut library = Library::new(Reservations(&mut attempts));
    let mut work = Bibliography {
        kind: ReferenceKind::JournalArticle,
        title: "Group".into(),
        authors: Vec::new(),
        year: None,
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: Vec::new(),
    };
    assert_eq!(
        register(&mut library, "", &work, "{title}")?,
        ReferenceId(42)
    );
    assert!(matches!(
        register(&mut library, "Group", &work, "{title}"),
        Err(RegistrationError::DuplicateCitationKey)
    ));
    work.title = "Unavailable".into();
    assert!(matches!(
        register(&mut library, "", &work, "{title}"),
        Err(RegistrationError::Storage(_))
    ));
    assert_eq!(
        attempts,
        ["Group", "Group-2", "Group-3", "Group", "Unavailable"]
    );
    Ok(())
}
