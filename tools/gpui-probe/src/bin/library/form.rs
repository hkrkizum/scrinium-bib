use reference_domain::{Author, Bibliography, CitationKey, ReferenceKind};

/// Uncommitted contents of the registration panel.
#[derive(Default)]
pub(crate) struct Draft {
    pub title: String,
    pub key: String,
    pub year: String,
    pub kind: Option<ReferenceKind>,
    pub organization: bool,
    pub family: String,
    pub given: String,
    pub container_title: String,
    pub doi: String,
}

/// Input that needs correction before submitting a command.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FormError {
    Title,
    Key,
    Year,
}

impl Draft {
    /// Preserve the original fields and omit blank optional values.
    pub(crate) fn parse(&self) -> Result<(String, Bibliography), FormError> {
        if self.title.trim().is_empty() {
            return Err(FormError::Title);
        }
        CitationKey::new(&self.key).ok_or(FormError::Key)?;
        let optional = |value: &String| (!value.trim().is_empty()).then(|| value.clone());
        let year = optional(&self.year)
            .map(|year| year.trim().parse().map_err(|_| FormError::Year))
            .transpose()?;
        let authors = if self.organization {
            optional(&self.family).map(Author::Organization)
        } else if self.family.trim().is_empty() && self.given.trim().is_empty() {
            None
        } else {
            Some(Author::Person {
                family: self.family.clone(),
                given: self.given.clone(),
            })
        };
        Ok((
            self.key.clone(),
            Bibliography {
                kind: self.kind.unwrap_or(ReferenceKind::JournalArticle),
                title: self.title.clone(),
                authors: authors.into_iter().collect(),
                year,
                container_title: optional(&self.container_title),
                doi: optional(&self.doi),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_fields_and_optional_year_are_validated_before_saving() -> Result<(), FormError> {
        let mut form = Draft::default();
        assert_eq!(form.parse(), Err(FormError::Title));
        form.title = "Test title".into();
        assert_eq!(form.parse(), Err(FormError::Key));
        form.key = "study 2024".into();
        assert_eq!(form.parse(), Err(FormError::Key));
        form.key = "study2024a".into();
        form.year = "202x".into();
        assert_eq!(form.parse(), Err(FormError::Year));
        form.year.clear();
        let (key, work) = form.parse()?;
        assert_eq!(key, "study2024a");
        assert_eq!(work.title, "Test title");
        assert_eq!(work.year, None);
        assert_eq!(work.container_title, None);
        assert_eq!(work.doi, None);
        assert!(work.authors.is_empty());
        Ok(())
    }

    #[test]
    fn group_and_person_are_distinct_and_preserve_the_original_title() -> Result<(), FormError> {
        let mut form = Draft {
            title: "Title: original!".into(),
            key: "group2025".into(),
            year: "2025".into(),
            family: "Research Group".into(),
            given: "Unused".into(),
            organization: true,
            kind: Some(ReferenceKind::Report),
            ..Draft::default()
        };
        let (_, work) = form.parse()?;
        assert_eq!(work.kind, ReferenceKind::Report);
        assert_eq!(work.year, Some(2025));
        assert_eq!(
            work.authors,
            [Author::Organization("Research Group".into())]
        );
        form.organization = false;
        form.family = "Jones".into();
        form.given = "Jo".into();
        form.container_title = "Pilot Journal".into();
        form.doi = "10.1234/Example".into();
        let (_, work) = form.parse()?;
        assert_eq!(
            work.authors,
            [Author::Person {
                family: "Jones".into(),
                given: "Jo".into()
            }]
        );
        assert_eq!(work.title, form.title);
        assert_eq!(work.container_title.as_deref(), Some("Pilot Journal"));
        assert_eq!(work.doi.as_deref(), Some("10.1234/Example"));
        Ok(())
    }
}
