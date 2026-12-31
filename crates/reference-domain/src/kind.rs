use std::{collections::HashMap, sync::LazyLock};

macro_rules! kinds {
    ($($variant:ident => $code:literal, $name:literal;)+) => {
        /// Type of publication, independent of the source file format.
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum ReferenceKind {
            $(#[doc = $name] $variant,)+
        }

        impl ReferenceKind {
            /// Standard types in selection order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// Stable code used by the library database.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $code,)+ }
            }

            /// Parse a stored code without silently reclassifying unknown values.
            pub fn from_code(code: &str) -> Option<Self> {
                match code { $($code => Some(Self::$variant),)+ _ => None }
            }

            /// Standard English display name.
            pub const fn name_en(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }
        }
    };
}

kinds! {
    JournalArticle => "article-journal", "Journal Article";
    ElectronicArticle => "electronic-article", "Electronic Article";
    Serial => "serial", "Serial";
    MagazineArticle => "magazine-article", "Magazine Article";
    NewspaperArticle => "newspaper-article", "Newspaper Article";
    Book => "book", "Book";
    EditedBook => "edited-book", "Edited Book";
    ElectronicBook => "electronic-book", "Electronic Book";
    Chapter => "chapter", "Book Section";
    ElectronicBookSection => "electronic-book-section", "Electronic Book Section";
    Pamphlet => "pamphlet", "Pamphlet";
    ConferencePaper => "conference-paper", "Conference Paper";
    ConferenceProceeding => "conference-proceeding", "Conference Proceeding";
    Presentation => "presentation", "Presentation";
    Thesis => "thesis", "Thesis";
    Report => "report", "Report";
    GovernmentDocument => "government-document", "Government Document";
    Manuscript => "manuscript", "Manuscript";
    UnpublishedWork => "unpublished-work", "Unpublished Work";
    Grant => "grant", "Grant";
    Preprint => "preprint", "Preprint";
    WorkingPaper => "working-paper", "Working Paper";
    Dataset => "dataset", "Dataset";
    ComputerProgram => "computer-program", "Computer Program";
    MultimediaApplication => "multimedia-application", "Multimedia Application";
    AggregatedDatabase => "aggregated-database", "Aggregated Database";
    OnlineDatabase => "online-database", "Online Database";
    Patent => "patent", "Patent";
    Standard => "standard", "Standard";
    Bill => "bill", "Bill";
    Case => "case", "Case";
    Hearing => "hearing", "Hearing";
    LegalRuleOrRegulation => "legal-rule-or-regulation", "Legal Rule or Regulation";
    Statute => "statute", "Statute";
    Dictionary => "dictionary", "Dictionary";
    DictionaryEntry => "dictionary-entry", "Dictionary Entry";
    Encyclopedia => "encyclopedia", "Encyclopedia";
    EncyclopediaArticle => "encyclopedia-article", "Encyclopedia Article";
    Catalog => "catalog", "Catalog";
    AncientText => "ancient-text", "Ancient Text";
    ClassicalWork => "classical-work", "Classical Work";
    WebPage => "web-page", "Web Page";
    Blog => "blog", "Blog";
    DiscussionForum => "discussion-forum", "Discussion Forum";
    SocialMedia => "social-media", "Social Media";
    BlogPost => "blog-post", "Blog Post";
    ForumPost => "forum-post", "Forum Post";
    PersonalCommunication => "personal-communication", "Personal Communication";
    Interview => "interview", "Interview";
    PressRelease => "press-release", "Press Release";
    Email => "email", "Email";
    Letter => "letter", "Letter";
    InstantMessage => "instant-message", "Instant Message";
    AudiovisualMaterial => "audiovisual-material", "Audiovisual Material";
    FilmOrBroadcast => "film-or-broadcast", "Film or Broadcast";
    Music => "music", "Music";
    OnlineMultimedia => "online-multimedia", "Online Multimedia";
    Podcast => "podcast", "Podcast";
    TelevisionEpisode => "television-episode", "Television Episode";
    Film => "film", "Film";
    RadioBroadcast => "radio-broadcast", "Radio Broadcast";
    TvBroadcast => "tv-broadcast", "TV Broadcast";
    AudioRecording => "audio-recording", "Audio Recording";
    VideoRecording => "video-recording", "Video Recording";
    Artwork => "artwork", "Artwork";
    ChartOrTable => "chart-or-table", "Chart or Table";
    Equation => "equation", "Equation";
    Figure => "figure", "Figure";
    Map => "map", "Map";
    Document => "document", "Document";
    Other => "other", "Other";
}

struct Form {
    name: &'static str,
    fields: Vec<&'static str>,
}

static FORMS: LazyLock<HashMap<&str, Form>> = LazyLock::new(|| {
    include_str!("types.tsv")
        .lines()
        .filter_map(|line| {
            let (code, rest) = line.split_once('\t')?;
            let (name, fields) = rest.split_once('\t')?;
            Some((
                code,
                Form {
                    name,
                    fields: fields.split_ascii_whitespace().collect(),
                },
            ))
        })
        .collect()
});

impl ReferenceKind {
    /// Japanese display name.
    pub fn name_ja(self) -> &'static str {
        FORMS
            .get(self.as_str())
            .map_or(self.name_en(), |form| form.name)
    }

    /// Suggested additional fields in display order. Other fields remain valid.
    pub fn recommended_fields(self) -> &'static [&'static str] {
        FORMS
            .get(self.as_str())
            .map_or(&[], |form| form.fields.as_slice())
    }
}

fn metadata_catalog() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("fields-ja.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
}

/// Standard metadata keys in catalog order, including import-only fields.
pub fn metadata_keys() -> impl Iterator<Item = &'static str> {
    metadata_catalog().map(|(key, _)| key)
}

/// Japanese display label, preserving unknown source field names verbatim.
pub fn field_name_ja(name: &str) -> &str {
    static FIELDS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| metadata_catalog().collect());
    FIELDS.get(name).copied().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{ReferenceKind, field_name_ja, metadata_keys};

    #[test]
    fn catalog_has_unique_labeled_keys_including_import_fields() {
        let keys = metadata_keys().collect::<Vec<_>>();
        let unique = keys.iter().copied().collect::<HashSet<_>>();
        assert_eq!(keys.len(), unique.len());
        for key in [
            "mesh",
            "affiliation",
            "keyword",
            "notes",
            "cited-doi",
            "cited-pmid",
            "cited-id",
            "library-id",
            "orcid",
        ] {
            assert!(unique.contains(key), "{key}");
        }
        for kind in ReferenceKind::ALL {
            for key in kind.recommended_fields() {
                assert!(unique.contains(key), "{key}");
            }
        }
        assert!(
            keys.iter()
                .all(|key| !key.is_empty() && !field_name_ja(key).is_empty())
        );
    }
}
