//! Compare with the ordinary, independently verified Word standard export.
use reference_word_docx::Document;
use std::{env, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let input = args.next().ok_or("Expected an input path")?;
    let output = args.next().ok_or("Expected a new output path")?;
    Document::open(Path::new(&input))?.word_standard_copy(Path::new(&output))?;
    docx_compare::report_peak();
    Ok(())
}
