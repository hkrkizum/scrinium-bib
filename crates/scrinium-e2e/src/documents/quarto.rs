//! Compare Pandoc and Quarto output with fixture records and rendered links.
#[path = "render.rs"]
mod render;

use self::render::{parse_docx, parse_html};
use super::{BTreeMap, Document, MAIN, MIB, Package, Path, Result, W, fs, one};
use crate::environment::{Owned, Profile};
use serde_json::{Value, json};
use std::{
    env,
    io::{Read, Seek},
    path::PathBuf,
    process::Command,
    time::Duration,
};

type Titles = BTreeMap<String, String>;
const Q2: &str = "q266d8055c0b1dd795";
const DIALECTS: [(&str, &str, &str); 3] = [
    ("csl_json", "json", "csljson"),
    ("bib_latex", "bib", "biblatex"),
    ("bib_tex", "bib", "bibtex"),
];
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn continuations(tree: &Value, scanned: &[&str]) -> Result {
    fn collect<'a>(value: &'a Value, found: &mut Vec<&'a str>) -> Result {
        match value {
            Value::Object(map) => {
                if let Some(id) = map.get("citationId") {
                    found.push(id.as_str().ok_or("Invalid citation ID")?)
                }
                for v in map.values() {
                    collect(v, found)?
                }
            }
            Value::Array(list) => {
                for v in list {
                    collect(v, found)?
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut found = vec![];
    collect(tree, &mut found)?;
    found.sort_unstable();
    let mut actual = scanned.to_vec();
    actual.sort_unstable();
    let expected = [
        ["group2025"; 3].as_slice(),
        &["study2024a"; 6],
        &["study2024b"; 6],
    ]
    .concat();
    if found != expected || actual != expected {
        return Err(format!("Continuation mismatch: {found:?}, {actual:?}").into());
    }
    Ok(())
}

fn locators(rows: &Value, lossless: bool) -> Result {
    let rows = rows.as_array().ok_or("Invalid CSL JSON")?;
    for (key, issue, page) in [
        ("study2024a", Value::Null, Value::Null),
        ("study2024b", json!("3"), json!("85-90")),
    ] {
        let row = one(rows.iter().filter(|v| v["id"] == key), key)?;
        if row["issue"] != issue || row["page"] != page {
            return Err(format!("Wrong issue or page: {row}").into());
        }
        if row["number"] != "e12345" && (lossless || !row["number"].is_null()) {
            return Err(format!("Wrong article number: {row}").into());
        }
    }
    Ok(())
}

fn execute(cmd: &mut Command, seconds: u64) -> Result {
    Owned::spawn(cmd)?
        .close(Duration::from_secs(seconds))
        .map_err(|e| format!("{cmd:?}: {e}").into())
}

fn output(cmd: &mut Command) -> Result<Vec<u8>> {
    // Capture large Pandoc JSON without a full pipe stalling the child.
    let mut file = tempfile::tempfile()?;
    execute(cmd.stdout(file.try_clone()?), 30)?;
    file.rewind()?;
    let mut data = vec![];
    file.take(4 * MIB).read_to_end(&mut data)?;
    Ok(data)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Pandoc,
    Quarto,
    Q2,
}

struct Trial {
    profile: Profile,
    exporter: PathBuf,
    renderer: PathBuf,
    mode: Mode,
}

impl Trial {
    fn command(&self) -> Command {
        self.profile.command(&self.renderer)
    }

    fn compare_readers(&self) -> Result {
        let file = Path::new(ROOT).join("tests/fixtures/continued.qmd");
        let tree = output(
            self.command()
                .args(["--from", "markdown", "--to", "json"])
                .arg(&file),
        )?;
        let scan = output(self.profile.command(&self.exporter).arg(&file).arg("scan"))?;
        continuations(
            &serde_json::from_slice(&tree)?,
            &serde_json::from_slice::<Vec<&str>>(&scan)?,
        )?;
        println!("Pandoc and scanner agree on all 15 occurrences");
        for (dialect, suffix, reader) in DIALECTS {
            let file = self
                .profile
                .root()
                .join(format!("locators-{dialect}.{suffix}"));
            execute(
                self.profile
                    .command(&self.exporter)
                    .arg(&file)
                    .args(["locators", dialect]),
                30,
            )?;
            let values = output(
                self.command()
                    .args(["--from", reader, "--to", "csljson", "--fail-if-warnings"])
                    .arg(&file),
            )?;
            locators(&serde_json::from_slice(&values)?, reader == "csljson")?;
            println!("{dialect}: verified issue, page and article numbers");
        }
        Ok(())
    }

    fn render(
        &self,
        directory: &Path,
        fmt: &str,
        public: bool,
        titles: &Titles,
        groups: &[Vec<&str>],
    ) -> Result {
        let stem = if public { "public" } else { "smoke" };
        let input = format!("{stem}.qmd");
        let output = format!("{stem}.{fmt}");
        let mut cmd = self.command();
        cmd.current_dir(directory);
        if self.mode == Mode::Pandoc {
            cmd.args(["--from", "markdown"]);
            if public {
                cmd.arg("--lua-filter=scrinium.lua");
            }
            cmd.args(["--citeproc", &input, "-o", &output]);
        } else {
            cmd.args(["render", &input, "--to", fmt, "--quiet"]);
            if public {
                cmd.arg("--no-execute");
            }
        }
        if !public {
            cmd.args(["-M", "link-citations:true"]);
        }
        cmd.arg(if self.mode == Mode::Q2 {
            "--strict"
        } else {
            "--fail-if-warnings"
        });
        execute(&mut cmd, 120)?;
        let path = directory.join(&output);
        let raw = if fmt == "html" {
            fs::read_to_string(path)?
        } else {
            Package::open(&fs::read(path)?)?.xml(MAIN, 4 * MIB)?
        };
        let page = if fmt == "html" {
            parse_html(&raw)?
        } else {
            parse_docx(&raw, titles)?
        };
        page.verify(groups, titles)?;
        if public
            && (raw.contains("\u{5c71}\u{7530}-2026")
                || raw.contains("Yamada-2026")
                || !page.text.contains("42"))
        {
            return Err(format!("{output}: leaked author hint or missing locator").into());
        }
        Ok(())
    }

    fn public_labels(&self) -> Result {
        let first = "rsehp42w6ebgxhjaw7z3sc5xfbm";
        let second = "raaaaaaaaaaaaaaaaaaaaaaaaaa";
        let folder = self.profile.root();
        let rows = json!([{"id":first,"type":"book","title":"Test One"},{"id":second,"type":"book","title":"Test Two"}]);
        fs::write(folder.join("public.json"), serde_json::to_vec(&rows)?)?;
        fs::copy(
            Path::new(ROOT).join("crates/reference-citation/src/quarto/scrinium.lua"),
            folder.join("scrinium.lua"),
        )?;
        let ja = "\u{5c71}\u{7530}-2026";
        let source = format!(
            "---\nbibliography: public.json\nlink-citations: true\nfilters: [scrinium.lua]\n---\n\n1 [@{{{first}--{ja}}}]\u{3002}\n2 [@{{{first}--Yamada-2026}}]\u{3002}\n3 [@{{{second}--{ja}}}, p. 42]\u{3002}\n"
        );
        fs::write(folder.join("public.qmd"), source)?;
        let groups = [vec![first], vec![first], vec![second]];
        for fmt in ["html", "docx"] {
            self.render(folder, fmt, true, &titles(&rows)?, &groups)?;
            println!("public/{fmt}: 3 citations, 2 permanent IDs");
        }
        Ok(())
    }

    fn export(&self, expected: &Value, edition: &str) -> Result {
        let titles = titles(expected)?;
        let mut source = fs::read_to_string(Path::new(ROOT).join("tests/fixtures/smoke.qmd"))?;
        let first = if self.mode == Mode::Q2 {
            source = source.replace("@study2024a", &format!("@{Q2}")).replacen(
                "bibliography:",
                "lang: ja\nbibliography:",
                1,
            );
            Q2
        } else {
            "study2024a"
        };
        let groups = [vec![first, "study2024b"], vec!["group2025"], vec![first]];
        for (dialect, suffix, _) in DIALECTS {
            let folder = self.profile.root().join(edition).join(dialect);
            fs::create_dir_all(&folder)?;
            let name = format!("references.{suffix}");
            let path = folder.join(&name);
            let mut cmd = self.profile.command(&self.exporter);
            cmd.current_dir(&folder).arg(&path).args([edition, dialect]);
            if self.mode == Mode::Q2 {
                cmd.arg("legacy");
            }
            execute(&mut cmd, 30)?;
            let data = fs::read_to_string(path)?;
            if data.contains("PRIVATE") {
                return Err(format!("{dialect}: exported private data").into());
            }
            if suffix == "json" && &serde_json::from_str::<Value>(&data)? != expected {
                return Err("Unexpected exported fields, data or keys".into());
            }
            fs::write(
                folder.join("smoke.qmd"),
                source.replace("references.json", &name),
            )?;
            for fmt in ["html", "docx"] {
                self.render(&folder, fmt, false, &titles, &groups)
                    .map_err(|e| format!("{edition}/{dialect}/{fmt}: {e}"))?;
                println!("{edition}/{dialect}/{fmt}: 3 clusters, 4 citations, 3 references");
            }
        }
        Ok(())
    }
}

fn titles(records: &Value) -> Result<Titles> {
    records
        .as_array()
        .ok_or("Expected list of records")?
        .iter()
        .map(|row| {
            Ok((
                row["id"].as_str().ok_or("Missing ID")?.to_owned(),
                row["title"].as_str().ok_or("Missing title")?.to_owned(),
            ))
        })
        .collect()
}

pub(super) fn run(path: &Path, flags: &[String]) -> Result {
    let (mode, variable, name) = match flags {
        [] => (Mode::Quarto, "QUARTO_BIN", "quarto"),
        [flag] if flag == "--pandoc" => (Mode::Pandoc, "PANDOC_BIN", "pandoc"),
        [flag] if flag == "--q2" => (Mode::Q2, "Q2_BIN", "q2"),
        _ => return Err("Expected zero flags, --pandoc or --q2".into()),
    };
    let renderer = env::var_os(variable).map_or_else(|| PathBuf::from(name), PathBuf::from);
    let renderer = if renderer.components().count() > 1 {
        renderer.canonicalize()?
    } else {
        renderer
    };
    let trial = Trial {
        profile: Profile::new()?,
        exporter: path.canonicalize()?,
        renderer,
        mode,
    };
    let mut expected: Value = serde_json::from_slice(&fs::read(
        Path::new(ROOT).join("tests/fixtures/references.json"),
    )?)?;
    if mode == Mode::Q2 {
        expected[0]["id"] = json!(Q2);
    }
    if mode != Mode::Quarto {
        trial.public_labels()?;
    }
    if mode == Mode::Pandoc {
        trial.compare_readers()?;
    }
    trial.export(&expected, "original")?;
    let title = expected[0]["title"]
        .as_str()
        .ok_or("Missing original title")?;
    expected[0]["title"] = json!(format!("{title} (Revised)"));
    trial.export(&expected, "corrected")
}

#[cfg(test)]
#[path = "quarto_tests.rs"]
mod tests;
