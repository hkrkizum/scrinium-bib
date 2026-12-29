use super::{Paragraph, Span};
use std::ops::Range;

/// A contiguous replacement, excluding the matching prefix and suffix.
pub(super) struct Edit {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

impl Edit {
    /// Compute the part of the virtual list that needs remeasurement.
    pub(super) fn between<T: Eq>(before: &[T], after: &[T]) -> Self {
        let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
        let tail = before[start..]
            .iter()
            .rev()
            .zip(after[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Self {
            old: start..before.len() - tail,
            new: start..after.len() - tail,
        }
    }

    /// Keep a paragraph in view even if the entire bibliography is reformatted.
    pub(super) fn anchor(&self, index: usize) -> usize {
        if index >= self.old.end {
            index - self.old.len() + self.new.len()
        } else {
            index.min(self.new.end)
        }
    }
}

/// Only local identifiers generated below can trigger an action.
pub(super) fn picked(url: &str) -> Option<usize> {
    url.strip_prefix("site-")?.parse().ok()
}

fn literal(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\n' => out.push_str("<br>"),
            _ => out.push(ch),
        }
    }
}

fn run(out: &mut String, text: &str, span: &Span, error_bg: u32) {
    if let Some(site) = span.site {
        out.push_str(&format!(r#"<a href="site-{site}">"#));
    }
    if span.error {
        out.push_str(&format!(r##"<mark color="#{error_bg:06x}">"##));
    }
    let tags = [
        (span.bold, "<b>", "</b>"),
        (span.italic, "<i>", "</i>"),
        (span.superscript, "<sup>", "</sup>"),
        (span.subscript, "<sub>", "</sub>"),
    ];
    for (enabled, open, _) in tags {
        if enabled {
            out.push_str(open);
        }
    }
    literal(out, text);
    for (enabled, _, close) in tags.into_iter().rev() {
        if enabled {
            out.push_str(close);
        }
    }
    if span.error {
        out.push_str("</mark>");
    }
    if span.site.is_some() {
        out.push_str("</a>");
    }
}

/// Feed GPUI's native rich text component only our own inline markup.
/// Manuscript content is always literal, including HTML, paths and URLs.
pub(super) fn markup(paragraph: &Paragraph, error_bg: u32) -> String {
    let mut out = String::with_capacity(paragraph.text.len() + 32);
    let mut cursor = 0;
    out.push_str("<p>");
    for span in &paragraph.spans {
        let Some(gap) = paragraph.text.get(cursor..span.range.start) else {
            continue;
        };
        let Some(text) = paragraph.text.get(span.range.clone()) else {
            continue;
        };
        literal(&mut out, gap);
        run(&mut out, text, span, error_bg);
        cursor = span.range.end;
    }
    literal(&mut out, &paragraph.text[cursor..]);
    out.push_str("</p>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_and_deletion_move_the_anchor_with_the_original_text() {
        let before = ["title", "first", "second"];
        let after = ["title", "new", "first", "second"];
        let edit = Edit::between(&before, &after);
        assert_eq!(edit.old, 1..1);
        assert_eq!(edit.new, 1..2);
        assert_eq!(edit.anchor(2), 3);
        let reverse = Edit::between(&after, &before);
        assert_eq!(reverse.anchor(3), 2);
        assert_eq!(reverse.anchor(1), 1);
    }

    #[test]
    fn reformatting_does_not_jump_to_the_first_changed_paragraph() {
        let edit = Edit::between(&["a", "b", "c", "d"], &["A", "b", "C", "d"]);
        assert_eq!(edit.new, 0..3);
        assert_eq!(edit.anchor(2), 2);
        assert!(Edit::between(&["a"], &["a"]).new.is_empty());
        assert_eq!(Edit::between(&["a"], &[]).anchor(0), 0);
    }

    fn citation(range: Range<usize>) -> Span {
        Span {
            range,
            site: Some(4),
            error: false,
            bold: false,
            italic: false,
            superscript: false,
            subscript: false,
        }
    }

    #[test]
    fn words_are_literal_and_only_generated_citation_targets_can_be_clicked() {
        let prefix = "\u{6587} <a href='file:/'> & ";
        let paragraph = Paragraph {
            text: format!("{prefix}[3]\nend"),
            spans: vec![Span {
                bold: true,
                italic: true,
                superscript: true,
                ..citation(prefix.len()..prefix.len() + 3)
            }],
        };
        let html = markup(&paragraph, 0xff0000);
        assert!(html.contains("&lt;a href='file:/'&gt; &amp;"));
        assert_eq!(html.matches("<a ").count(), 1);
        assert!(html.contains(r#"<a href="site-4"><b><i><sup>[3]</sup></i></b></a>"#));
        assert!(html.contains("<br>end"));
        assert_eq!(picked("site-4"), Some(4));
        assert_eq!(picked("https://site-4"), None);
    }

    #[test]
    fn invalid_byte_boundaries_do_not_hide_plain_text_or_a_later_diagnostic() {
        let paragraph = Paragraph {
            text: "\u{6587}@missing".into(),
            spans: vec![
                citation(0..1),
                citation(1..999),
                Span {
                    error: true,
                    subscript: true,
                    ..citation(3..11)
                },
            ],
        };
        let html = markup(&paragraph, 0xff1234);
        assert!(html.contains('\u{6587}'));
        assert!(html.contains(r##"<mark color="#ff1234">"##));
        assert!(html.contains("<sub>@missing</sub>"));
        assert_eq!(html.matches("@missing").count(), 1);
    }
}
