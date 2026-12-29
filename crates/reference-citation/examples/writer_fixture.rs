//! Render every insertion in the Writer acceptance journey using Scrinium's CSL engine.
#[path = "../../../tests/fixtures/writer.rs"]
mod writer;

use reference_citation::{BUILTINS, document};
use serde_json::json;
use writer::{TestResult, plain, site, works};

fn main() -> TestResult {
    let sources = works()?;
    let sites = [site(1, 1), site(2, 2), site(3, 1)];
    let mut steps = Vec::new();
    for count in 1..=sites.len() {
        let layout = document::render(BUILTINS[0], "en-US", &sources, &sites[..count])?;
        let citations: Vec<_> = layout
            .citations
            .iter()
            .map(|(id, text)| (*id, plain(text)))
            .collect();
        let bibliography: Vec<_> = layout
            .bibliography
            .iter()
            .map(|(id, text)| (id.0, plain(text)))
            .collect();
        steps.push(json!({"citations": citations, "bibliography": bibliography}));
    }
    serde_json::to_writer(std::io::stdout().lock(), &steps)?;
    Ok(())
}
