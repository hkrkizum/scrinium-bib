//! Serialize safe output from the same runs that back the preview.
use crate::{Error, Result, RichText, Run};
use std::{io::Write, path::Path};
use url::Url;

/// The two clipboard representations of one immutable result.
#[derive(Clone, Debug)]
pub struct Document {
    /// Text grouped into one line per entry.
    pub plain: String,
    /// HTML fragment suitable for a clipboard supporting formatted text.
    pub html: String,
    /// Whether plain text drops semantic styling.
    pub lossy: bool,
}

impl Document {
    /// Format the completed selection. Empty rows cannot be silently skipped.
    pub fn new(rows: &[RichText], hanging_indent: bool) -> Result<Self> {
        if rows.is_empty() {
            return Err(Error::Invalid("No output".into()));
        }
        let mut doc = Self {
            plain: String::new(),
            html: String::new(),
            lossy: false,
        };
        for row in rows {
            if !row.iter().any(|span| !span.text.trim().is_empty())
                || row.iter().any(|span| span.text.contains('\0'))
            {
                return Err(Error::Invalid("Incomplete output".into()));
            }
            if !doc.plain.is_empty() {
                doc.plain.push('\n');
            }
            doc.html.push_str(if hanging_indent {
                "<p style=\"margin:0 0 0 2em;text-indent:-2em\">"
            } else {
                "<p style=\"margin:0\">"
            });
            for span in row {
                doc.plain.push_str(&span.text);
                doc.lossy |= span.superscript || span.subscript || span.bold || span.italic;
                fragment(&mut doc.html, span);
            }
            doc.html.push_str("</p>");
        }
        Ok(doc)
    }

    /// Write a complete UTF-8 file without overwriting a pre-existing destination.
    pub fn save(&self, path: &Path, html: bool) -> Result<()> {
        let directory = path
            .parent()
            .ok_or_else(|| Error::Invalid("Missing output folder".into()))?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        if html {
            file.write_all(b"<!doctype html><html><head><meta charset=\"utf-8\"><title>Scrinium Bib</title></head><body>")?;
            file.write_all(self.html.as_bytes())?;
            file.write_all(b"</body></html>")?;
        } else {
            file.write_all(self.plain.as_bytes())?;
        }
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("<br>"),
            _ => out.push(ch),
        }
    }
}

fn fragment(out: &mut String, span: &Run) {
    let link = span
        .url
        .as_deref()
        .and_then(|url| Url::parse(url).ok())
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        });
    if let Some(url) = &link {
        out.push_str("<a href=\"");
        escape(out, url.as_str());
        out.push_str("\">");
    }
    let tags = [
        (span.italic, "<em>", "</em>"),
        (span.bold, "<strong>", "</strong>"),
        (span.superscript, "<sup>", "</sup>"),
        (span.subscript, "<sub>", "</sub>"),
    ];
    for (on, open, _) in tags {
        if on {
            out.push_str(open);
        }
    }
    escape(out, &span.text);
    for (on, _, end) in tags.into_iter().rev() {
        if on {
            out.push_str(end);
        }
    }
    if link.is_some() {
        out.push_str("</a>");
    }
}
