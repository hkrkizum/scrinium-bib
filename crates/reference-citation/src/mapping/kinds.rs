//! Hayagriva's CSL kind depends on both the entry and its parent.
use hayagriva::types::EntryType as T;
use reference_domain::ReferenceKind as K;

/// Fidelity of the conversion to the style processor's CSL type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    /// The CSL type represents the source family.
    Direct(&'static str),
    /// This is the closest available CSL type.
    Approximate(&'static str),
    /// No reliable equivalent. Render a generic document with a warning.
    Unsupported,
}

/// Return the CSL mapping used for a stored publication type.
pub fn classification(kind: K) -> Mapping {
    shape(kind).0
}

pub(super) fn shape(kind: K) -> (Mapping, T, Option<T>) {
    use self::Mapping::{Approximate, Direct, Unsupported};
    match kind {
        K::JournalArticle | K::ElectronicArticle => {
            (Direct("article-journal"), T::Article, Some(T::Periodical))
        }
        K::MagazineArticle => (
            Approximate("article-journal"),
            T::Article,
            Some(T::Periodical),
        ),
        K::NewspaperArticle => (Direct("article-newspaper"), T::Article, Some(T::Newspaper)),
        K::Book | K::EditedBook | K::ElectronicBook => (Direct("book"), T::Book, None),
        K::Chapter | K::ElectronicBookSection => (Direct("chapter"), T::Chapter, Some(T::Book)),
        K::ConferencePaper => (Direct("paper-conference"), T::Article, Some(T::Proceedings)),
        K::ConferenceProceeding => (Approximate("book"), T::Proceedings, None),
        K::Thesis => (Direct("thesis"), T::Thesis, None),
        K::Report => (Direct("report"), T::Report, None),
        K::Manuscript => (Direct("manuscript"), T::Manuscript, None),
        K::UnpublishedWork => (Approximate("manuscript"), T::Manuscript, None),
        K::Preprint => (Direct("article"), T::Article, Some(T::Repository)),
        K::WorkingPaper | K::GovernmentDocument | K::Standard | K::PressRelease => {
            (Approximate("report"), T::Report, None)
        }
        K::ComputerProgram => (Direct("software"), T::Repository, None),
        K::MultimediaApplication => (Approximate("software"), T::Repository, None),
        K::Patent => (Direct("patent"), T::Patent, None),
        K::Case => (Direct("legal_case"), T::Case, None),
        K::Dictionary
        | K::Encyclopedia
        | K::Catalog
        | K::ClassicalWork
        | K::AncientText
        | K::Pamphlet => (Approximate("book"), T::Book, None),
        K::DictionaryEntry => (
            Approximate("entry-encyclopedia"),
            T::Entry,
            Some(T::Reference),
        ),
        K::EncyclopediaArticle => (Direct("entry-encyclopedia"), T::Entry, Some(T::Reference)),
        K::WebPage => (Direct("webpage"), T::Web, Some(T::Web)),
        K::Blog | K::DiscussionForum | K::AggregatedDatabase | K::OnlineDatabase => {
            (Approximate("webpage"), T::Web, Some(T::Web))
        }
        K::BlogPost => (Direct("post-weblog"), T::Article, Some(T::Blog)),
        K::SocialMedia | K::ForumPost => (Approximate("post"), T::Post, Some(T::Thread)),
        K::Film => (Direct("motion_picture"), T::Video, None),
        K::FilmOrBroadcast | K::VideoRecording => (Approximate("motion_picture"), T::Video, None),
        K::Music => (Approximate("song"), T::Audio, None),
        K::Artwork => (Direct("graphic"), T::Artwork, None),
        K::Figure | K::ChartOrTable | K::Map => (Approximate("graphic"), T::Artwork, None),
        K::Document => (Direct("document"), T::Misc, None),
        K::Grant
        | K::Serial
        | K::Dataset
        | K::Bill
        | K::Hearing
        | K::LegalRuleOrRegulation
        | K::Statute
        | K::Presentation
        | K::PersonalCommunication
        | K::Interview
        | K::Email
        | K::Letter
        | K::InstantMessage
        | K::AudiovisualMaterial
        | K::OnlineMultimedia
        | K::Podcast
        | K::TelevisionEpisode
        | K::RadioBroadcast
        | K::TvBroadcast
        | K::AudioRecording
        | K::Equation
        | K::Other => (Unsupported, T::Misc, None),
    }
}
