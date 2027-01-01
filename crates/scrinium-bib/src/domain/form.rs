use reference_domain::{Author, Bibliography, MetadataField, Reference, ReferenceKind};

/// Uncommitted contents of the registration or edit panel.
#[derive(Default, PartialEq)]
pub struct Draft {
    /// Title before whitespace validation.
    pub title: String,
    /// Citation key before validation.
    pub key: String,
    /// Year as typed, including incomplete input.
    pub year: String,
    /// Selected type, if any.
    pub kind: Option<ReferenceKind>,
    /// Authors in display order.
    pub authors: Vec<Author>,
    /// Journal or other containing publication.
    pub container_title: String,
    /// Digital object identifier.
    pub doi: String,
    /// PubMed identifier.
    pub pmid: String,
    /// Unabridged abstract.
    pub abstract_text: String,
    /// Additional fields, including hidden and author-linked values.
    pub metadata: Vec<MetadataField>,
}

impl From<&Reference> for Draft {
    fn from(original: &Reference) -> Self {
        let work = &original.bibliography;
        Self {
            title: work.title.clone(),
            key: original.citation_key.label().to_owned(),
            year: work.year.map(|year| year.to_string()).unwrap_or_default(),
            kind: Some(work.kind),
            authors: work.authors.clone(),
            container_title: work.container_title.clone().unwrap_or_default(),
            doi: work.doi.clone().unwrap_or_default(),
            pmid: work.pmid.clone().unwrap_or_default(),
            abstract_text: work.abstract_text.clone().unwrap_or_default(),
            metadata: work.metadata.clone(),
        }
    }
}

/// Input that needs correction before submitting a command.
#[derive(Debug, PartialEq, Eq)]
pub enum FormError {
    /// Missing title.
    Title,
    /// Invalid citation key.
    Key,
    /// Invalid publication year.
    Year,
    /// Incomplete required author.
    Author,
}

/// Single-line inputs would otherwise silently drop these characters.
pub fn single_line(text: &str) -> String {
    text.replace(['\r', '\n', '\t'], " ")
}

/// Preserve the stored spelling when the user changed another field.
pub fn field_value(original: &str, display: &str) -> String {
    if original.contains(['\r', '\n', '\t']) && single_line(original) == display {
        original.to_owned()
    } else {
        display.to_owned()
    }
}

/// Editable text for one row, including values temporarily hidden by a type switch.
#[derive(Clone, Default)]
pub struct AuthorDraft {
    saved: bool,
    /// Select the group name instead of the personal name.
    pub organization: bool,
    /// Family name as typed.
    pub family: String,
    /// Given name as typed.
    pub given: String,
    /// Organization name as typed.
    pub group: String,
}

impl From<Option<Author>> for AuthorDraft {
    fn from(author: Option<Author>) -> Self {
        match author {
            Some(Author::Person { family, given }) => Self {
                saved: true,
                family,
                given,
                ..Self::default()
            },
            Some(Author::Organization(group)) => Self {
                saved: true,
                organization: true,
                group,
                ..Self::default()
            },
            None => Self::default(),
        }
    }
}

impl AuthorDraft {
    /// A type switch must not silently discard a saved author or hidden input.
    pub fn checked(self) -> Result<Option<Author>, FormError> {
        let Self {
            saved,
            organization,
            family,
            given,
            group,
        } = self;
        let (author, hidden) = if organization {
            (
                Author::Organization(group),
                !family.trim().is_empty() || !given.trim().is_empty(),
            )
        } else {
            (Author::Person { family, given }, !group.trim().is_empty())
        };
        checked_author(author, saved || hidden)
    }
}

/// A saved author must be explicitly removed rather than lost on a type switch.
pub fn checked_author(author: Author, required: bool) -> Result<Option<Author>, FormError> {
    let empty = match &author {
        Author::Organization(name) => name.trim().is_empty(),
        Author::Person { family, given } => family.trim().is_empty() && given.trim().is_empty(),
    };
    match (empty, required) {
        (true, true) => Err(FormError::Author),
        (true, false) => Ok(None),
        (false, _) => Ok(Some(author)),
    }
}

/// Keep linked fields with the original author after reordering or removal.
/// An explicitly removed author leaves their field unassigned.
pub fn relink(metadata: &mut [MetadataField], order: &[usize]) {
    for field in metadata {
        if let Some(author) = field.author {
            field.author = order.iter().position(|&old| old == author);
        }
    }
}

/// Blank author inputs may be omitted only when no field refers to them.
pub fn link_saved_authors(
    metadata: &mut [MetadataField],
    order: &[usize],
) -> Result<(), FormError> {
    if metadata
        .iter()
        .filter_map(|field| field.author)
        .any(|i| !order.contains(&i))
    {
        return Err(FormError::Author);
    }
    relink(metadata, order);
    Ok(())
}

impl Draft {
    /// Preserve the original fields and omit blank optional values.
    pub fn parse(&self) -> Result<(String, Bibliography), FormError> {
        if !reference_domain::valid_title(&self.title) {
            return Err(FormError::Title);
        }
        // Only an empty field requests automatic naming on registration.
        if !reference_domain::valid_citation_label(&self.key) {
            return Err(FormError::Key);
        }
        let optional = |value: &String| (!value.trim().is_empty()).then(|| value.clone());
        let year = optional(&self.year)
            .map(|year| year.trim().parse().map_err(|_| FormError::Year))
            .transpose()?;
        Ok((
            self.key.clone(),
            Bibliography {
                kind: self.kind.unwrap_or(ReferenceKind::JournalArticle),
                title: self.title.clone(),
                authors: self.authors.clone(),
                year,
                container_title: optional(&self.container_title),
                doi: optional(&self.doi),
                pmid: optional(&self.pmid),
                abstract_text: optional(&self.abstract_text),
                metadata: self.metadata.clone(),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_domain::{CitationKey, ReferenceId};

    #[test]
    fn unchanged_single_line_fields_keep_original_line_breaks_and_tabs() {
        let raw = "First\nSecond\tEdition";
        let display = single_line(raw);
        assert_eq!(display, "First Second Edition");
        assert_eq!(field_value(raw, &display), raw);
        assert_eq!(field_value(raw, "Edited"), "Edited");
    }

    #[test]
    fn inactive_text_is_preserved_and_requires_a_replacement() -> Result<(), FormError> {
        let mut row = AuthorDraft::from(None);
        row.family = "First\nFamily".into();
        row.given = "Given".into();
        row.organization = true;
        assert_eq!(row.clone().checked(), Err(FormError::Author));
        row.group = "Institute".into();
        assert_eq!(
            row.clone().checked()?,
            Some(Author::Organization("Institute".into()))
        );
        row.organization = false;
        assert_eq!(
            row.clone().checked()?,
            Some(Author::Person {
                family: "First\nFamily".into(),
                given: "Given".into()
            })
        );
        row.family.clear();
        row.given.clear();
        assert_eq!(row.clone().checked(), Err(FormError::Author));
        row.group.clear();
        assert_eq!(row.checked()?, None);
        Ok(())
    }

    #[test]
    fn untouched_authors_keep_their_kind_and_order_without_active_inputs() -> Result<(), FormError>
    {
        let authors: Vec<_> = (0..100)
            .map(|i| {
                if i % 2 == 0 {
                    Author::Organization(format!("Group {i}"))
                } else {
                    Author::Person {
                        family: format!("Family {i}"),
                        given: String::new(),
                    }
                }
            })
            .collect();
        let mut rows: Vec<_> = authors
            .iter()
            .cloned()
            .map(|a| AuthorDraft::from(Some(a)))
            .collect();
        for (row, author) in rows.iter().zip(authors) {
            assert_eq!(row.clone().checked()?, Some(author));
        }
        rows[0].group.clear();
        assert_eq!(rows[0].clone().checked(), Err(FormError::Author));
        Ok(())
    }

    #[test]
    fn switching_the_author_type_requires_a_replacement_or_explicit_removal() {
        let blank = Author::Organization(" ".into());
        assert_eq!(checked_author(blank.clone(), true), Err(FormError::Author));
        assert_eq!(checked_author(blank, false), Ok(None));
        let group = Author::Organization("Research Group".into());
        assert_eq!(checked_author(group.clone(), true), Ok(Some(group)));
    }

    #[test]
    fn opening_an_existing_work_preserves_order_and_all_fields() -> Result<(), FormError> {
        let original = Reference {
            id: ReferenceId(42),
            citation_key: CitationKey::new("study2024a").ok_or(FormError::Key)?,
            bibliography: Bibliography {
                kind: ReferenceKind::Chapter,
                title: "Original title".into(),
                authors: vec![
                    Author::Organization("Research Group".into()),
                    Author::Person {
                        family: "Yamada".into(),
                        given: "Taro".into(),
                    },
                ],
                year: Some(2024),
                container_title: Some("A book".into()),
                doi: Some("10.1234/Original".into()),
                pmid: Some("00123456".into()),
                metadata: vec![MetadataField {
                    name: "affiliation".into(),
                    value: "Institute".into(),
                    author: Some(0),
                }],
                abstract_text: Some("Background\r\n\n  Findings.\n".into()),
            },
        };
        let mut draft = Draft::from(&original);
        let (key, work) = draft.parse()?;
        assert_eq!(work, original.bibliography);
        assert_eq!(key, original.citation_key.as_str());
        draft.title = "Revised".into();
        draft.authors.reverse();
        relink(&mut draft.metadata, &[1, 0]);
        draft.year.clear();
        draft.doi.clear();
        let (key, changed) = draft.parse()?;
        assert_eq!(key, "study2024a");
        assert_eq!(changed.year, None);
        assert_eq!(changed.doi, None);
        assert_eq!(changed.pmid, original.bibliography.pmid);
        assert_eq!(changed.abstract_text, original.bibliography.abstract_text);
        assert_eq!(changed.authors[0], original.bibliography.authors[1]);
        assert_eq!(changed.authors[1], original.bibliography.authors[0]);
        assert_eq!(changed.metadata[0].author, Some(1));
        relink(&mut draft.metadata, &[0]);
        assert_eq!(draft.metadata[0].author, None);
        assert_eq!(draft.metadata[0].value, "Institute");
        Ok(())
    }

    #[test]
    fn pmid_and_multiline_abstract_can_be_entered_and_cleared() -> Result<(), FormError> {
        let mut draft = Draft {
            title: "Study".into(),
            key: "study2024a".into(),
            pmid: "00123456".into(),
            abstract_text: "Methods\n\nResults\n".into(),
            ..Draft::default()
        };
        let (_, work) = draft.parse()?;
        assert_eq!(work.pmid.as_deref(), Some("00123456"));
        assert_eq!(work.abstract_text.as_deref(), Some("Methods\n\nResults\n"));

        draft.pmid.clear();
        draft.abstract_text = " \n\t ".into();
        let (_, cleared) = draft.parse()?;
        assert_eq!(cleared.pmid, None);
        assert_eq!(cleared.abstract_text, None);
        Ok(())
    }

    #[test]
    fn linking_an_empty_input_row_must_not_silently_remove_an_author_link() {
        let mut fields = [MetadataField {
            name: "affiliation".into(),
            value: "Institute".into(),
            author: Some(1),
        }];
        assert_eq!(
            link_saved_authors(&mut fields, &[0, 2]),
            Err(FormError::Author)
        );
        assert_eq!(fields[0].author, Some(1));
        assert_eq!(link_saved_authors(&mut fields, &[1, 2]), Ok(()));
        assert_eq!(fields[0].author, Some(0));
    }

    #[test]
    fn empty_author_rows_do_not_create_phantom_people() -> Result<(), FormError> {
        let person = Author::Person {
            family: String::new(),
            given: " ".into(),
        };
        assert_eq!(checked_author(person.clone(), false)?, None);
        assert_eq!(checked_author(person, true), Err(FormError::Author));
        Ok(())
    }

    #[test]
    fn required_fields_and_optional_year_are_validated_before_saving() -> Result<(), FormError> {
        let mut form = Draft::default();
        assert_eq!(form.parse(), Err(FormError::Title));
        form.title = "Test title".into();
        assert_eq!(form.parse()?.0, "");
        form.key = " ".into();
        assert_eq!(form.parse(), Err(FormError::Key));
        form.key = "study 2024".into();
        assert_eq!(form.parse()?.0, "study 2024");
        form.key = "a\nb".into();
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
        assert_eq!(work.pmid, None);
        assert_eq!(work.abstract_text, None);
        assert!(work.authors.is_empty());
        Ok(())
    }

    #[test]
    fn group_and_person_are_distinct_and_preserve_the_original_title() -> Result<(), FormError> {
        let mut form = Draft {
            title: "Title: original!".into(),
            key: "group2025".into(),
            year: "2025".into(),
            authors: vec![Author::Organization("Research Group".into())],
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
        form.authors = vec![Author::Person {
            family: "Jones".into(),
            given: "Jo".into(),
        }];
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
