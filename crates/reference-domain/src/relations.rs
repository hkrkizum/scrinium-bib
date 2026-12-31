//! Evidence within one caller-supplied set of reports. No external resolution.
use crate::{
    Author, Bibliography, Reference, ReferenceId, citation_token,
    identity::Identity,
    public_link::{bare_doi, numeric_pmid},
};
use std::collections::{BTreeMap, BTreeSet};

const LIMIT: usize = 20_000;

/// The observed evidence determines direction, never a similarity score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Relation {
    /// The source bibliography explicitly names the target by identifier.
    Citation,
    /// A project field points to the target. This does not imply citation.
    ProjectLink,
    /// The two reports share a credited name or ORCID. Undirected.
    SharedAuthor,
}

/// A single link and the observation supporting it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    /// Citing paper, field owner, or lower ID of an unordered pair.
    pub from: ReferenceId,
    /// Cited paper, field value, or higher ID of an unordered pair.
    pub to: ReferenceId,
    /// Direction and interpretation.
    pub kind: Relation,
    /// Metadata field with identifier, project field name, or author credit.
    pub source: String,
}

/// A pair of distinct credits on the same byline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coauthors {
    /// Report supplying the byline.
    pub work: ReferenceId,
    /// Earlier credit in publication order.
    pub first: String,
    /// Later credit in publication order.
    pub second: String,
}

/// Local report network, retaining the source for each observation.
#[derive(Clone, Debug, Default)]
pub struct Network {
    /// Directed and undirected paper links.
    pub edges: Vec<Edge>,
    /// Author pairs with their joint publication.
    pub pairs: Vec<Coauthors>,
    /// Explicit links unresolved in scope, ambiguous or pointing to self.
    pub unresolved: usize,
    /// Some edges or pairs were omitted to keep the graph bounded.
    pub truncated: bool,
}

fn doi(text: &str) -> Option<String> {
    let id = bare_doi(text);
    let (registrant, suffix) = id.strip_prefix("10.")?.split_once('/')?;
    (!registrant.is_empty()
        && registrant.bytes().all(|b| b.is_ascii_digit())
        && !suffix.is_empty()
        && !suffix.chars().any(char::is_whitespace))
    .then(|| id.to_ascii_lowercase())
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier {
    Doi(String),
    Pmid(String),
    Token([u8; 16]),
}

fn target(field: &str, text: &str) -> Option<Identifier> {
    let id = || citation_token(text.strip_prefix('@').unwrap_or(text)).map(Identifier::Token);
    match field {
        "cited-doi" | "reference-doi" => doi(text).map(Identifier::Doi),
        "cited-pmid" | "reference-pmid" => numeric_pmid(text).map(Identifier::Pmid),
        "cited-id" | "reference-id" => id(),
        _ => doi(text).map(Identifier::Doi).or_else(id).or_else(|| {
            text.split_once([':', '\u{ff1a}'])?;
            numeric_pmid(text).map(Identifier::Pmid)
        }),
    }
}

fn orcid(value: &str) -> Option<String> {
    let value = value.trim();
    let id = value.strip_prefix("https://orcid.org/").unwrap_or(value);
    let digits: String = id.chars().filter(|c| *c != '-').collect();
    if digits.len() != 16 || !digits.is_ascii() {
        return None;
    }
    let (body, check) = digits.split_at(15);
    let sum = body
        .chars()
        .try_fold(0, |sum, ch| Some((sum + ch.to_digit(10)?) * 2 % 11))?;
    let expected = (12 - sum) % 11;
    if !matches!((expected, check), (10, "X")) && check != expected.to_string() {
        return None;
    }
    Some(format!(
        "{}-{}-{}-{}",
        &digits[..4],
        &digits[4..8],
        &digits[8..12],
        &digits[12..]
    ))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Credit {
    Ambiguous,
    Orcid(String),
    Person(String, String),
    Group(String),
}

fn credits(paper: &Reference) -> Vec<(Credit, String)> {
    let mut ids = BTreeMap::new();
    for f in &paper.bibliography.metadata {
        if let Some(i) = f.author
            && f.name.eq_ignore_ascii_case("orcid")
            && let Some(id) = orcid(&f.value)
        {
            ids.entry(i).or_insert_with(BTreeSet::new).insert(id);
        }
    }
    let mut result = vec![];
    for (i, author) in paper.bibliography.authors.iter().enumerate() {
        let (key, label) = match author {
            Author::Person { family, given } => {
                let family = family.trim();
                let given = given.trim();
                let label = format!("{family}, {given}");
                if let Some(ids) = ids.get(&i) {
                    if ids.len() != 1 {
                        result.push((Credit::Ambiguous, label));
                        continue;
                    }
                    if let Some(id) = ids.first() {
                        result.push((Credit::Orcid(id.clone()), format!("{label} (ORCID {id})")));
                        continue;
                    }
                }
                (
                    Credit::Person(family.to_lowercase(), given.to_lowercase()),
                    label,
                )
            }
            Author::Organization(group) => (
                Credit::Group(group.trim().to_lowercase()),
                group.trim().to_owned(),
            ),
        };
        result.push((key, label));
    }
    result
}

impl Credit {
    fn comparable(&self) -> bool {
        match self {
            Self::Person(f, g) => !f.is_empty() && !g.is_empty(),
            Self::Group(name) => !name.is_empty(),
            Self::Orcid(_) => true,
            Self::Ambiguous => false,
        }
    }
}

impl Network {
    fn link(&mut self, from: ReferenceId, to: Option<ReferenceId>, kind: Relation, source: String) {
        if let Some(to) = to.filter(|&id| id != from) {
            if self.edges.len() < LIMIT {
                self.edges.push(Edge {
                    from,
                    to,
                    kind,
                    source,
                });
            } else {
                self.truncated = true;
            }
        } else {
            self.unresolved += 1;
        }
    }

    fn bylines(&mut self, papers: &[Reference]) {
        let mut groups = BTreeMap::<Credit, Vec<(ReferenceId, String)>>::new();
        for p in papers {
            let list = credits(p);
            let mut seen = BTreeSet::new();
            let mut previous = Vec::<&String>::new();
            for (key, label) in &list {
                if !key.comparable() || !seen.insert(key) {
                    continue;
                }
                for first in &previous {
                    if self.pairs.len() == LIMIT {
                        self.truncated = true;
                        break;
                    }
                    self.pairs.push(Coauthors {
                        work: p.id,
                        first: (*first).clone(),
                        second: label.clone(),
                    });
                }
                previous.push(label);
            }
            for (key, label) in list {
                if key.comparable() {
                    groups.entry(key).or_default().push((p.id, label));
                }
            }
        }
        for mut group in groups.into_values() {
            group.sort_by_key(|(id, _)| *id);
            group.dedup_by_key(|(id, _)| *id);
            for (i, (from, label)) in group.iter().enumerate() {
                for (to, _) in &group[i + 1..] {
                    if self.edges.len() == LIMIT {
                        self.truncated = true;
                        return;
                    }
                    self.link(*from, Some(*to), Relation::SharedAuthor, label.clone());
                }
            }
        }
    }
}

/// Match explicit citation fields and project links against unique in-scope
/// identifiers. No guessing from a title, mutable label or abstract. Each
/// collection is limited to 20,000 items; explicit links take precedence.
pub fn network(papers: &[Reference], links: &[(ReferenceId, ReferenceId, String)]) -> Network {
    let mut graph = Network::default();
    let mut ids = BTreeMap::new();
    let mut scope = BTreeSet::new();
    for p in papers {
        scope.insert(p.id);
        let bib = &p.bibliography;
        for id in [
            bib.doi.as_deref().and_then(doi).map(Identifier::Doi),
            bib.pmid
                .as_deref()
                .and_then(numeric_pmid)
                .map(Identifier::Pmid),
            p.citation_key
                .public_id()
                .and_then(citation_token)
                .map(Identifier::Token),
        ]
        .into_iter()
        .flatten()
        {
            ids.entry(id)
                .and_modify(|v| *v = None)
                .or_insert(Some(p.id));
        }
    }
    for p in papers {
        // NBIB's SO ("citation") describes this paper, not the cited works.
        for f in &p.bibliography.metadata {
            let field = f.name.trim().to_ascii_lowercase().replace('_', "-");
            if f.author.is_some()
                || !matches!(
                    field.as_str(),
                    "cited-doi"
                        | "cited-pmid"
                        | "cited-id"
                        | "reference-doi"
                        | "reference-pmid"
                        | "reference-id"
                        | "references"
                        | "cites"
                )
            {
                continue;
            }
            for value in f.value.lines().map(str::trim).filter(|s| !s.is_empty()) {
                let destination =
                    target(&field, value).and_then(|id| ids.get(&id).copied().flatten());
                graph.link(
                    p.id,
                    destination,
                    Relation::Citation,
                    format!("{} = {value}", f.name),
                );
            }
        }
    }
    for (from, to, source) in links {
        let dest = (scope.contains(from) && scope.contains(to)).then_some(*to);
        graph.link(*from, dest, Relation::ProjectLink, source.clone());
    }
    graph.bylines(papers);
    graph.edges.sort();
    graph.edges.dedup();
    graph
}

/// Review evidence only; comparison does not alter either record.
#[derive(Clone, Debug, PartialEq)]
pub struct Duplicate {
    /// Smaller local ID.
    pub left: ReferenceId,
    /// Larger local ID.
    pub right: ReferenceId,
    /// Matching non-empty DOI.
    pub doi: bool,
    /// Matching numeric PubMed accession.
    pub pmid: bool,
    /// Either DOI or PMID disagrees when both values are available.
    pub conflict: bool,
    /// Titles match after removing case, width, punctuation and spacing.
    pub title: bool,
    /// Both publication years are known and equal.
    pub year: bool,
    /// First credited author matches.
    pub author: bool,
    /// Similarity in the caller's single feature space, if measurable.
    pub cosine: Option<f32>,
}

/// Candidate pairs ordered by bibliographic evidence.
#[derive(Clone, Debug, Default)]
pub struct Candidates {
    /// Manual review queue, with each unordered pair at most once.
    pub rows: Vec<Duplicate>,
    /// A comparison bucket or the total result hit its limit.
    pub truncated: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Block {
    Doi(String),
    Pmid(String),
    Title(String),
    Byline(Option<i32>, Credit),
}

fn blocks(paper: &Reference, identity: &Identity) -> Vec<Block> {
    let b = &paper.bibliography;
    let mut keys = Vec::new();
    if let Some(id) = doi(&identity.doi) {
        keys.push(Block::Doi(id));
    }
    if let Some(id) = numeric_pmid(&identity.pmid) {
        keys.push(Block::Pmid(id));
    }
    let title: String = crate::discovery::fold(&b.title)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    if !title.is_empty() {
        keys.push(Block::Title(title));
    }
    if let Some((first, _)) = credits(paper).into_iter().next()
        && first.comparable()
    {
        keys.push(Block::Byline(b.year, first));
    }
    keys
}

fn cosine(x: &[f32], y: &[f32]) -> Option<f32> {
    if x.len() != y.len() {
        return None;
    }
    let (mut dot, mut a, mut b) = (0., 0., 0.);
    for (&i, &j) in x.iter().zip(y) {
        let (i, j) = (f64::from(i), f64::from(j));
        dot += i * j;
        a += i * i;
        b += j * j;
    }
    let score = dot / (a * b).sqrt();
    score.is_finite().then(|| score.clamp(-1., 1.) as f32)
}

/// Block by DOI, PMID, normalized title or (year, first author). Only the
/// last route requires cosine >= 0.95. Each record is compared to at most
/// 16 earlier neighbors per block; return at most 20,000 candidate pairs.
/// Supply one vector per paper, all from the same model and input format.
pub fn duplicates_by(
    papers: &[Reference],
    vectors: Option<&[Vec<f32>]>,
    identity: fn(&Bibliography) -> Identity,
) -> Candidates {
    let vectors = vectors.filter(|v| v.len() == papers.len());
    let identities: Vec<_> = papers.iter().map(|p| identity(&p.bibliography)).collect();
    let features: Vec<_> = papers
        .iter()
        .zip(&identities)
        .map(|(p, id)| blocks(p, id))
        .collect();
    let mut groups = BTreeMap::new();
    for (i, keys) in features.iter().enumerate() {
        for key in keys {
            if let Block::Byline(year, _) = key
                && (vectors.is_none() || year.is_none())
            {
                continue;
            }
            groups.entry(key).or_insert_with(Vec::new).push(i);
        }
    }
    let mut queue = Candidates::default();
    'search: for (key, mut group) in groups {
        group.sort_by_key(|&i| papers[i].id);
        for (n, &j) in group.iter().enumerate() {
            queue.truncated |= n > 16;
            for &i in &group[n.saturating_sub(16)..n] {
                let left = papers[i].id;
                let right = papers[j].id;
                let a = &features[i];
                let b = &features[j];
                // Only the strongest shared block scores a pair.
                if left == right || a.iter().find(|k| b.contains(k)) != Some(key) {
                    continue;
                }
                if queue.rows.len() == LIMIT {
                    queue.truncated = true;
                    break 'search;
                }
                let score = vectors.and_then(|v| cosine(&v[i], &v[j]));
                if matches!(key, Block::Byline(..)) && !score.is_some_and(|s| s >= 0.95) {
                    continue;
                }
                let shared =
                    |is: fn(&Block) -> bool| a.iter().any(|key| is(key) && b.contains(key));
                let doi = shared(|k| matches!(k, Block::Doi(_)));
                let pmid = shared(|k| matches!(k, Block::Pmid(_)));
                let title = shared(|k| matches!(k, Block::Title(_)));
                let author = matches!((a.last(),b.last()), (Some(Block::Byline(_,x)), Some(Block::Byline(_,y))) if x==y);
                let year = papers[i]
                    .bibliography
                    .year
                    .is_some_and(|y| Some(y) == papers[j].bibliography.year);
                queue.rows.push(Duplicate {
                    left,
                    right,
                    doi,
                    pmid,
                    title,
                    author,
                    year,
                    conflict: identities[i].conflicts(&identities[j]),
                    cosine: score,
                });
            }
        }
    }
    queue.rows.sort_by_key(|row| {
        (
            !(row.doi || row.pmid),
            row.conflict,
            !row.title,
            !row.author,
            !row.year,
            row.left,
            row.right,
        )
    });
    queue
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duplicates(papers: &[Reference], vectors: Option<&[Vec<f32>]>) -> Candidates {
        duplicates_by(papers, vectors, |b| {
            Identity::of(
                b,
                |s| bare_doi(s).to_lowercase(),
                |s| numeric_pmid(s).unwrap_or_default(),
            )
        })
    }
    use crate::{Bibliography, CitationKey, MetadataField, ReferenceKind};

    fn paper(id: u8, title: &str) -> Option<Reference> {
        Some(Reference {
            id: ReferenceId(id.into()),
            citation_key: CitationKey::new(format!("entry-{id}"))?.with_token([id; 16]),
            bibliography: Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: title.into(),
                authors: vec![],
                year: None,
                container_title: None,
                doi: None,
                pmid: None,
                abstract_text: None,
                metadata: vec![],
            },
        })
    }

    fn field(name: &str, value: &str) -> MetadataField {
        MetadataField {
            name: name.into(),
            value: value.into(),
            author: None,
        }
    }

    fn author(given: &str) -> Author {
        Author::Person {
            family: "Test".into(),
            given: given.into(),
        }
    }

    #[test]
    fn explicit_identifiers_are_directional_and_ambiguous_citations_are_not_guessed()
    -> Result<(), &'static str> {
        let mut a = paper(1, "A").ok_or("paper")?;
        let mut b = paper(2, "B").ok_or("paper")?;
        let mut c = paper(3, "C").ok_or("paper")?;
        b.bibliography.doi = Some("https://doi.org/10.1234/B".into());
        c.bibliography.pmid = Some("PMID:023".into());
        a.bibliography.metadata = vec![
            field("cited-doi", "doi:10.1234/b"),
            field("cited-doi", "doi:10.1234/b"),
            field("reference_PMID", "\u{ff10}23\n23"),
            field("references", "PMID: 023"),
            field("cites", "10.3333/absent"),
            field("citation", "10.1234/b"),
            field("notes", "PMID:023"),
            field("cited-id", "entry-2"),
            field("cited-id", a.citation_key.publication()),
        ];
        b.bibliography.metadata = vec![field(
            "cited-id",
            &format!("@{}", c.citation_key.publication()),
        )];
        let links = [
            (a.id, b.id, "Follow-up".into()),
            (b.id, ReferenceId(123), "Outside".into()),
        ];
        let reports = [a, b, c];
        let result = network(&reports, &links);
        assert_eq!(result.edges.len(), 5);
        assert_eq!(result.unresolved, 5);
        assert!(result.edges.iter().any(|e| e.from == ReferenceId(1)
            && e.to == ReferenceId(2)
            && e.kind == Relation::Citation
            && e.source.contains("cited-doi")
            && e.source.contains("10.1234/b")));
        assert!(
            result
                .edges
                .iter()
                .any(|e| e.kind == Relation::ProjectLink && e.source == "Follow-up")
        );
        let mut duplicate = paper(4, "D").ok_or("paper")?;
        duplicate.bibliography.doi = reports[1].bibliography.doi.clone();
        let mut ambiguous = reports.to_vec();
        ambiguous.push(duplicate);
        let result = network(&ambiguous, &[]);
        assert!(result.edges.iter().all(|e| !e.source.contains("cited-doi")));
        Ok(())
    }

    #[test]
    fn coauthors_prove_joint_byline_not_directed_citation() -> Result<(), &'static str> {
        let mut a = paper(1, "A").ok_or("paper")?;
        let mut b = paper(2, "B").ok_or("paper")?;
        let mut c = paper(3, "C").ok_or("paper")?;
        a.bibliography.authors = vec![author("Jane"), author("Jane"), author("John")];
        b.bibliography.authors = vec![author("  JANE  ")];
        c.bibliography.authors = vec![author("")];
        let graph = network(&[a, b, c], &[]);
        assert_eq!(graph.pairs.len(), 1);
        assert_eq!(graph.pairs[0].work, ReferenceId(1));
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].kind, Relation::SharedAuthor);
        assert!(graph.edges[0].source.contains("Jane"));
        Ok(())
    }

    #[test]
    fn an_author_id_takes_precedence_over_a_shared_spelling() -> Result<(), &'static str> {
        let mut a = paper(1, "A").ok_or("paper")?;
        a.bibliography.authors = vec![author("Jane")];
        let mut b = paper(2, "B").ok_or("paper")?;
        b.bibliography.authors = vec![author("Jane")];
        let mut c = paper(3, "C").ok_or("paper")?;
        c.bibliography.authors = vec![author("J.")];
        for (paper, id) in [
            (&mut a, "0000-0002-1825-0097"),
            (&mut b, "0000-0001-5109-3700"),
            (&mut c, "https://orcid.org/0000-0002-1825-0097"),
        ] {
            let mut f = field("orcid", id);
            f.author = Some(0);
            paper.bibliography.metadata.push(f);
        }
        let graph = network(&[a, b, c], &[]);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].to, ReferenceId(3));
        assert!(graph.edges[0].source.contains("0000-0002-1825-0097"));
        Ok(())
    }

    #[test]
    fn duplicates_retain_conflicts_and_do_not_use_similarity_alone() -> Result<(), &'static str> {
        let mut a = paper(1, "First result").ok_or("paper")?;
        let mut b = paper(2, "Other title").ok_or("paper")?;
        let mut c = paper(3, "\u{ff26}IRST: result").ok_or("paper")?;
        let d = paper(4, "Unrelated").ok_or("paper")?;
        a.bibliography.doi = Some("10.1234/ABC".into());
        b.bibliography.doi = Some(" DOI:10.1234/abc ".into());
        a.bibliography.pmid = Some("PMID:0023".into());
        b.bibliography.pmid = Some("23".into());
        c.bibliography.pmid = Some("0023".into());
        let reports = [a, b, c, d];
        let candidates = duplicates(&reports, Some(&vec![vec![1., 0.]; 4]));
        assert_eq!(candidates.rows.len(), 2);
        let a = &candidates.rows[0];
        assert!(a.pmid && a.title && !a.conflict);
        let b = &candidates.rows[1];
        assert!(b.doi && b.conflict && !b.pmid);
        assert_eq!(b.cosine, Some(1.));
        assert_eq!(duplicates(&reports, None).rows.len(), 2);
        Ok(())
    }

    #[test]
    fn same_year_author_and_cosine_can_suggest_a_retitled_preprint() -> Result<(), &'static str> {
        let mut papers = [paper(1, "A").ok_or("paper")?, paper(2, "B").ok_or("paper")?];
        for p in &mut papers {
            p.bibliography.year = Some(2020);
            p.bibliography.authors = vec![author("Jane")];
        }
        let candidates = duplicates(&papers, Some(&[vec![0., 2.], vec![0., 1.]]));
        let row = candidates.rows.first().ok_or("missing candidate")?;
        assert!(row.author && row.year && !row.title);
        for vectors in [
            vec![vec![1.]],
            vec![vec![1., 0.], vec![1.]],
            vec![vec![0.], vec![0.]],
            vec![vec![f32::NAN], vec![f32::NAN]],
        ] {
            assert!(duplicates(&papers, Some(&vectors)).rows.is_empty());
        }
        Ok(())
    }

    #[test]
    fn matching_author_is_evidence_even_when_year_is_different() -> Result<(), &'static str> {
        let mut a = paper(1, "A").ok_or("paper")?;
        let mut b = paper(2, "A").ok_or("paper")?;
        a.bibliography.authors.push(author("Jane"));
        b.bibliography.authors.push(author("Jane"));
        a.bibliography.year = Some(2021);
        b.bibliography.year = Some(2022);
        let candidates = duplicates(&[a, b], None);
        assert!(candidates.rows[0].author && !candidates.rows[0].year);
        Ok(())
    }

    #[test]
    fn conflicting_orcids_must_not_promote_a_secondary_author() -> Result<(), &'static str> {
        let mut a = paper(1, "A").ok_or("paper")?;
        let mut b = paper(2, "A").ok_or("paper")?;
        a.bibliography.authors = vec![author("Other"), author("Jane")];
        for id in ["0000-0002-1825-0097", "0000-0001-5109-3700"] {
            let mut f = field("orcid", id);
            f.author = Some(0);
            a.bibliography.metadata.push(f);
        }
        b.bibliography.authors.push(author("Jane"));
        a.bibliography.year = Some(2021);
        b.bibliography.year = Some(2021);
        let candidates = duplicates(&[a, b], None);
        assert!(!candidates.rows[0].author);
        Ok(())
    }

    #[test]
    fn bounded_when_every_paper_shares_a_title_and_author() -> Result<(), &'static str> {
        let mut base = paper(1, "Same").ok_or("paper")?;
        base.bibliography.authors.push(author("Jane"));
        let papers: Vec<_> = (1..=10_000)
            .map(|id| Reference {
                id: ReferenceId(id),
                ..base.clone()
            })
            .collect();
        let graph = network(&papers, &[]);
        assert!(graph.truncated && graph.edges.len() <= 20_000);
        let matches = duplicates(&papers, None);
        assert!(matches.truncated && matches.rows.len() <= 20_000);
        Ok(())
    }
}
