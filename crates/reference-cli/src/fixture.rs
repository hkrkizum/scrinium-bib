//! Seed a new file through the same registration and tagging use cases as the UI.

use std::path::Path;

use reference_application::Library;
use reference_domain::{Author, Bibliography, LabelId, LabelKind, MetadataField, ReferenceKind};
use reference_storage::SqliteStore;

use crate::{Profile, Result};

pub(super) const SEED: u32 = 17;

// A coprime stride permutes all 100,000 slots.
pub(super) fn slot(number: u32) -> usize {
    ((u64::from(number) * 48_271 + u64::from(SEED)) % 100_000) as usize
}

pub(super) fn seed(path: &Path, count: u32, profile: Profile) -> Result<LabelId> {
    let mut library = Library::new(SqliteStore::open(path)?);
    let mut topics = [const { Vec::new() }; 10];
    let mut stages = [const { Vec::new() }; 2];
    for number in 1..=count {
        let slot = slot(number);
        let topic = slot % topics.len();
        let mut work = bibliography(number, profile == Profile::Rich);
        if profile == Profile::Skew {
            work.title = "Repeated Study".into();
            work.year = Some(2024);
        }
        let id = library.register(&format!("ref{number:06}"), &work)?;
        topics[topic].push(id);
        stages[slot / 10 % 2].push(id);
    }
    let mut first = None;
    for (index, ids) in topics.iter().enumerate() {
        let tag = library.create_label(LabelKind::Tag, &format!("Topic {index}"))?;
        library.set_membership(tag.id, ids, true)?;
        first.get_or_insert(tag.id);
    }
    for (index, ids) in stages.iter().enumerate() {
        let tag = library.create_label(LabelKind::Tag, &format!("Stage {index}"))?;
        library.set_membership(tag.id, ids, true)?;
    }
    first.ok_or_else(|| "missing topic tag".into())
}

pub(super) fn bibliography(number: u32, rich: bool) -> Bibliography {
    let slot = slot(number);
    let topic = slot % 10;
    let subject = match topic {
        0 => "\u{3046}\u{3064} PHQ-9",
        1 => "\u{4e00}\u{81f4}\u{5ea6} \u{03ba}",
        _ => "\u{5c3a}\u{5ea6}\u{8a55}\u{4fa1} HAM-D",
    };
    let mut work = Bibliography {
        kind: ReferenceKind::JournalArticle,
        title: format!("{subject} Study {slot:05}"),
        year: Some(1986 + (slot / 20 % 40) as i32),
        authors: vec![
            Author::Person {
                family: "\u{5c71}\u{7530}".into(),
                given: format!("A{}", slot % 100),
            },
            Author::Organization(format!("Group {}", slot % 17)),
        ],
        container_title: Some(format!("Journal {}", slot % 23)),
        doi: Some(format!("10.1234/example.{number}")),
        pmid: Some(format!("{number:08}")),
        metadata: Vec::new(),
        abstract_text: Some(format!(
            "Synthetic observation {slot} in group {}.",
            slot % 17
        )),
    };
    if rich {
        enrich(&mut work, number, slot);
    }
    work
}

// Synthetic only. Keep the same titles, author prefixes, IDs and labels as
// the standard run to make the extra cost of dense records measurable.
fn enrich(work: &mut Bibliography, number: u32, slot: usize) {
    for i in 2..10 {
        work.authors.push(Author::Person {
            family: format!("Researcher {}", (slot + i) % 217),
            given: format!("Sample {i}"),
        });
    }
    for i in 0..work.authors.len() {
        work.metadata.push(MetadataField {
            name: "affiliation".into(),
            value: format!(
                "Laboratory {}, Synthetic Institute {}",
                (slot + i) % 29,
                slot % 11
            ),
            author: Some(i),
        });
    }
    for (name, count, vocabulary) in [("mesh", 22, 1_000), ("keyword", 5, 100)] {
        for i in 0..count {
            work.metadata.push(MetadataField {
                name: name.into(),
                value: format!("Synthetic {name} {:04}", (slot + i) % vocabulary),
                author: None,
            });
        }
    }
    let mut summary = format!("Synthetic record {number:06}. No real observations.\n");
    for i in 0..12 {
        summary.push_str(&format!(
            "Section {i}: simulated follow-up at site {} included {} participants in group {}. Outcomes were generated for testing pagination and search only.\n",
            slot % 23, (slot + 17 * i) % 479, (slot + i) % 17
        ));
    }
    work.abstract_text = Some(summary);
}
