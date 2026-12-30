use crate::{Error, Result, RichText, Run};
use hayagriva::citationberg::{Citation, FontStyle, FontWeight, VerticalAlign};
use hayagriva::{ElemChild, ElemChildren, ElemMeta, Formatted};

// The processor uses the layout's delimiter for consecutive years instead
// of CSL's default ", ". Correct only the separator before a collapsed date.
pub(super) fn year_delimiters(style: &Citation, body: &mut ElemChildren) {
    let Some(delimiter) = &style.layout.delimiter else {
        return;
    };
    let grouped = style.cite_group_delimiter.as_deref().unwrap_or(", ");
    for i in 1..body.0.len() {
        if let ElemChild::Elem(item) = &body.0[i]
            && matches!(item.meta, Some(ElemMeta::Entry(_)))
            && item.children.find_meta(&ElemMeta::Date).is_some()
            && item.children.find_names().is_none()
            && let ElemChild::Text(text) = &mut body.0[i - 1]
            && text.text == *delimiter
        {
            text.text = grouped.to_owned();
        }
    }
}

/// Flatten CSL elements into semantic text spans, never processor-generated HTML.
pub(super) fn convert(label: Option<ElemChild>, body: ElemChildren) -> Result<RichText> {
    let mut runs = Vec::new();
    if let Some(label) = label {
        append(&mut runs, label)?;
        if runs
            .last()
            .is_some_and(|r| !r.text.ends_with(char::is_whitespace))
        {
            runs.push(Run {
                text: " ".into(),
                ..Default::default()
            });
        }
    }
    let start = runs.len();
    for element in body.0 {
        append(&mut runs, element)?;
    }
    if runs[start..].iter().all(|r| r.text.trim().is_empty()) {
        return Err(Error::Invalid("Style produced empty text".into()));
    }
    Ok(runs)
}

fn append(runs: &mut RichText, child: ElemChild) -> Result<()> {
    match child {
        ElemChild::Elem(elem) => {
            for nested in elem.children.0 {
                append(runs, nested)?;
            }
        }
        ElemChild::Text(text) => span(runs, text, None),
        ElemChild::Link { text, url } => {
            let target = url::Url::parse(&url)
                .ok()
                .filter(|u| matches!(u.scheme(), "https" | "http"))
                .map(Into::into);
            span(runs, text, target);
        }
        ElemChild::Markup(_) | ElemChild::Transparent { .. } => {
            return Err(Error::Invalid("Unsupported output element".into()));
        }
    }
    Ok(())
}

fn span(runs: &mut RichText, formatted: Formatted, url: Option<String>) {
    let format = formatted.formatting;
    if !formatted.text.is_empty() {
        runs.push(Run {
            text: formatted.text,
            italic: format.font_style == FontStyle::Italic,
            bold: format.font_weight == FontWeight::Bold,
            superscript: format.vertical_align == VerticalAlign::Sup,
            subscript: format.vertical_align == VerticalAlign::Sub,
            url,
        });
    }
}

pub(super) fn punctuation_conflict(text: &RichText, title: &str) -> bool {
    let title = title.trim();
    if !title.ends_with(['.', '?', '!', '\u{3002}']) {
        return false;
    }
    let output: String = text.iter().map(|r| r.text.as_str()).collect();
    output
        .to_lowercase()
        .split_once(&title.to_lowercase())
        .is_some_and(|(_, suffix)| suffix.starts_with(['.', ',', ':', ';', '\u{3002}', '\u{3001}']))
}

// Apply after disambiguation and locator checks. Only remove the CSL
// author node, preserving the rendered year suffix and the bibliography.
// Require the exact punctuation of the bundled APA citation layout.
pub(super) fn without_apa_author(mut body: ElemChildren) -> Result<RichText> {
    use hayagriva::citationberg::taxonomy::NameVariable;
    let invalid = || Error::Invalid("Cannot isolate APA citation author".into());
    let [_, ElemChild::Elem(item), _] = body.0.as_mut_slice() else {
        return Err(invalid());
    };
    let [ElemChild::Elem(names), ElemChild::Text(delimiter), ..] = item.children.0.as_slice()
    else {
        return Err(invalid());
    };
    // APA's composer fallback may enclose the author. Require a real
    // rendered author node, not a substituted title, editor or publisher.
    if item.meta != Some(ElemMeta::Entry(0))
        || !matches!(names.meta, Some(ElemMeta::Names(_)))
        || names
            .children
            .find_meta(&ElemMeta::Name(NameVariable::Author, 0))
            .is_none()
        || delimiter.text != ", "
    {
        return Err(invalid());
    }
    item.children.0.drain(..2);
    convert(None, body)
}
