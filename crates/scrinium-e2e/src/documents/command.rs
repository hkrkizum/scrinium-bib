//! Dispatch a document trial without loading the desktop.
use super::{
    File, Path, Result, comparison, custom, fs, legacy, manuscripts, package, quarto, trial, viewer,
};
use std::io::Write;
/// Run one explicit non-GUI check. The first argument identifies the check.
pub fn run(args: &[String]) -> Result {
    let [command, file, rest @ ..] = args else {
        return Err("Expected document command and path".into());
    };
    let path = Path::new(file);
    match (command.as_str(), rest) {
        ("check-legacy", []) => {
            let report = legacy::inspect(&trial(path)?)?;
            println!("{report}");
            if report["status"] != "PASS" {
                return Err("Legacy field check failed".into());
            }
        }
        ("write-ooxml", []) => {
            let data = package(custom::fixture())?;
            custom::check(&data)?;
            File::create_new(path)?.write_all(&data)?;
            custom::check(&fs::read(path)?)?;
        }
        ("check-ooxml", []) => custom::check(&trial(path)?)?,
        ("docx-compare", []) => return comparison::run(&path.canonicalize()?),
        ("pdf-viewer", [folder]) => return viewer::run(&path.canonicalize()?, Path::new(folder)),
        ("quarto", _) => return quarto::run(path, rest),
        ("odt-worker", []) => return manuscripts::check_odt_worker(&path.canonicalize()?),
        ("native-docx", []) => {
            return manuscripts::exercise_documents(
                &path.canonicalize()?,
                crate::environment::Profile::new()?.root(),
            );
        }
        ("publish-docx" | "publish-odt", []) => {
            return manuscripts::trial(&path.canonicalize()?, command.ends_with("odt"), None);
        }
        ("writer-docx" | "writer-odt", []) => {
            return manuscripts::trial(
                &path.canonicalize()?,
                command.ends_with("odt"),
                Some("soffice"),
            );
        }
        ("writer-docx" | "writer-odt", [office]) => {
            return manuscripts::trial(
                &path.canonicalize()?,
                command.ends_with("odt"),
                Some(office),
            );
        }
        _ => return Err("Unexpected document command or arguments".into()),
    }
    Ok(())
}
