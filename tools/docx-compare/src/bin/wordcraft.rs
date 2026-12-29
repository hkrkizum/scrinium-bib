//! Read and write one unencrypted synthetic DOCX with the pinned WordCraft backend.
use std::{env, fs, io::Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let input = args.next().ok_or("Expected an input path")?;
    let output = args.next().ok_or("Expected a new output path")?;
    let doc = craft_docx::read(&fs::read(input)?)?;
    let bytes = craft_docx::write(&doc)?;
    fs::File::create_new(output)?.write_all(&bytes)?;
    docx_compare::report_peak();
    Ok(())
}
