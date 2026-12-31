//! A PDF preview borrows the worksheet input. Only a successful confirmation
//! for that cell can retire the original form.
use reference_domain::worksheet::Cell;

/// Input shown on entry to the PDF viewer, before a capture is selected.
#[derive(Default)]
pub struct PageDraft {
    initial: String,
    edited: bool,
}

impl PageDraft {
    /// Take a copy of the value to initialize an independent preview.
    pub fn new(saved: &Cell, form: Option<&str>) -> Self {
        let original = match saved {
            Cell::Value(s) => s.as_str(),
            _ => "",
        };
        let initial = form.unwrap_or(original);
        Self {
            initial: initial.to_owned(),
            edited: initial != original,
        }
    }

    /// Suggest extracted text only when the worksheet form is unedited.
    pub fn proposal<'a>(&'a self, candidate: Option<&'a str>) -> &'a str {
        candidate.filter(|_| !self.edited).unwrap_or(&self.initial)
    }

    /// A changed worksheet value cannot be dropped by adding a source to the old value.
    pub fn edited(&self) -> bool {
        self.edited
    }

    /// Escape can return to the original form if the preview itself is clean.
    pub fn changed(&self, text: &str, pending: bool) -> bool {
        pending || text != self.initial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_open_and_escape_return_to_the_unmodified_form() {
        let saved = Cell::Value("120".into());
        for typed in ["121", "  work in progress  ", ""] {
            let form = typed.to_owned();
            let preview = PageDraft::new(&saved, Some(&form));
            assert!(preview.edited());
            assert_eq!(preview.proposal(None), typed);
            assert!(!preview.changed(typed, false));
            assert!(preview.changed(typed, true));
            assert!(preview.changed("new edit", false));
            assert_eq!(preview.proposal(Some("value from PDF")), typed);
            assert_eq!(form, typed);
        }
    }

    #[test]
    fn capture_can_suggest_a_value_when_the_form_is_unedited() {
        for original in [None, Some("120")] {
            let preview = PageDraft::new(&Cell::Value("120".into()), original);
            assert!(!preview.edited());
            assert_eq!(preview.proposal(Some("121")), "121");
            assert_eq!(preview.proposal(None), "120");
            assert!(preview.changed("121", false));
        }
    }
}
