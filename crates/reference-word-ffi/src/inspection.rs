//! Partial diagnostics only. A Reading can never be turned into a write plan.

#[derive(Default)]
pub(crate) struct Reading {
    pub name: Option<String>,
    pub start: u32,
    pub end: u32,
    pub story: i32,
    pub read_only: bool,
    pub protected: bool,
    pub tracking: bool,
    pub revisions: u32,
    pub fields: u32,
    pub controls: u32,
}

impl Reading {
    pub(crate) fn report(&self) -> String {
        let mut report = format!(
            "inspection=partial\nwrite_allowed=false\nstory={}\nstart={}\nend={}\nmain_revisions={}\nmain_fields={}\ncontrols={}\n",
            self.story, self.start, self.end, self.revisions, self.fields, self.controls
        );
        if let Some(name) = &self.name {
            report.push_str(&format!("name={}\n", name.escape_default()));
        }
        for (blocked, reason) in [
            (self.story != 1, "not-main-story"),
            (self.start != self.end, "selection"),
            (self.read_only, "read-only"),
            (self.protected, "protection"),
            (self.tracking, "tracking"),
            (self.revisions != 0, "revisions"),
            (self.fields != 0, "unclassified-fields"),
            (self.controls != 0, "unclassified-controls"),
        ] {
            if blocked {
                report.push_str(&format!("blocker={reason}\n"));
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_story_counts_never_authorize_writing() {
        let snapshot = Reading {
            story: 1,
            ..Reading::default()
        };
        let report = snapshot.report();
        assert!(report.contains("inspection=partial"));
        assert!(report.contains("write_allowed=false"));
        assert!(!report.contains("name="));
        assert!(!report.contains("blocker="));
    }

    #[test]
    fn multiple_visible_risks_are_not_masked_by_the_first_one() {
        let report = Reading {
            story: 2,
            end: 20,
            read_only: true,
            protected: true,
            revisions: 1,
            fields: 3,
            controls: 4,
            ..Reading::default()
        }
        .report();
        for reason in [
            "not-main-story",
            "selection",
            "read-only",
            "protection",
            "revisions",
            "unclassified-fields",
            "unclassified-controls",
        ] {
            assert!(report.contains(&format!("blocker={reason}")));
        }
        assert!(!report.contains("blocker=tracking"));
    }

    #[test]
    fn name_is_explicit_and_cannot_inject_report_lines() {
        let report = Reading {
            name: Some("example\nwrite_allowed=true.docx".into()),
            tracking: true,
            ..Reading::default()
        }
        .report();
        assert!(report.contains("name=example\\nwrite_allowed=true.docx"));
        assert!(report.contains("blocker=tracking"));
        assert!(!report.lines().any(|l| l.starts_with("write_allowed=true")));
    }
}
