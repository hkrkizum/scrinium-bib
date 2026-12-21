//! RTF 1.x with ASCII control words and signed UTF-16 escapes.

use super::{Document, Result, RichText, Run, safe_link, save_parts, validate};
use std::path::Path;

impl Document {
    /// Generate a rich text document with one paragraph per rendered entry.
    pub fn rtf(rows: &[RichText], hanging_indent: bool) -> Result<String> {
        validate(rows)?;
        let mut out =
            String::from(r"{\rtf1\ansi\ansicpg1252\deff0\uc1{\fonttbl{\f0\fnil Arial;}}\f0\fs24");
        for row in rows {
            // A two-em indent at 12 points is 480 twips.
            out.push_str(if hanging_indent {
                r"\pard\li480\fi-480 "
            } else {
                r"\pard "
            });
            let mut after_cr = false;
            for span in row {
                append(&mut out, span, &mut after_cr);
            }
            out.push_str("\\par\n");
        }
        out.push('}');
        Ok(out)
    }

    /// Write the RTF document to a new file without replacing an existing file.
    pub fn save_rtf(path: &Path, rows: &[RichText], hanging_indent: bool) -> Result<()> {
        save_parts(path, &[&Self::rtf(rows, hanging_indent)?])
    }
}

fn append(out: &mut String, span: &Run, after_cr: &mut bool) {
    let link = safe_link(span);
    if let Some(url) = &link {
        out.push_str(r#"{\field{\*\fldinst{HYPERLINK ""#);
        out.push_str(url.as_str());
        out.push_str(r#""}}{\fldrslt "#);
    }
    // Scope every run so emphasis cannot leak to the next one.
    out.push('{');
    for (enabled, control) in [
        (span.bold, r"\b"),
        (span.italic, r"\i"),
        (span.superscript, r"\super"),
        (span.subscript, r"\sub"),
    ] {
        if enabled {
            out.push_str(control);
        }
    }
    if !out.ends_with('{') {
        out.push(' ');
    }
    for ch in span.text.chars() {
        match ch {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' if *after_cr => (),
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => out.push_str(r"\line "),
            '\t' => out.push_str(r"\tab "),
            ' '..='~' => out.push(ch),
            _ => {
                // RTF needs a signed 16-bit value and one fallback character
                // for each code unit, including both halves of a surrogate pair.
                for &unit in ch.encode_utf16(&mut [0; 2]).iter() {
                    out.push_str(r"\u");
                    out.push_str(&(unit as i16).to_string());
                    out.push('?');
                }
            }
        }
        *after_cr = ch == '\r';
    }
    out.push('}');
    if link.is_some() {
        out.push_str("}}");
    }
}
