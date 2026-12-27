//! Partial diagnostics only. A Reading can never be turned into a write plan.

use crate::InspectionError as Failure;

const WD_SELECTION_IP: i32 = 1;
const WD_MAIN_TEXT_STORY: i32 = 1;
const WD_NO_PROTECTION: i32 = -1;

// Only property reads are expressible here. No Automation types escape.
pub(crate) trait Properties: Sized {
    fn child(&self, key: &'static str) -> Result<Self, Failure>;
    fn integer(&self, key: &'static str) -> Result<i32, Failure>;
    fn flag(&self, key: &'static str) -> Result<bool, Failure>;
    fn name(&self) -> Result<String, Failure>;
    fn same_instance(&self, other: &Self) -> Result<(), Failure>;

    fn position(&self, key: &'static str) -> Result<u32, Failure> {
        self.integer(key)?
            .try_into()
            .map_err(|_| Failure::InvalidValue)
    }
}

pub(crate) fn inspect(app: &impl Properties, show_name: bool) -> Result<Reading, Failure> {
    if app.child("Documents")?.position("Count")? == 0 {
        return Err(Failure::NoDocument);
    }
    let doc = app.child("ActiveDocument")?;
    let selection = app.child("Selection")?;
    doc.same_instance(&selection.child("Document")?)?;
    let reading = Reading {
        name: show_name.then(|| doc.name()).transpose()?,
        start: selection.position("Start")?,
        end: selection.position("End")?,
        story: selection.integer("StoryType")?,
        selection_type: selection.integer("Type")?,
        read_only: doc.flag("ReadOnly")?,
        protected: doc.integer("ProtectionType")? != WD_NO_PROTECTION,
        tracking: doc.flag("TrackRevisions")?,
        revisions: doc.child("Revisions")?.position("Count")?,
        fields: doc.child("Fields")?.position("Count")?,
        controls: doc.child("ContentControls")?.position("Count")?,
    };
    let current = app.child("Selection")?;
    doc.same_instance(&app.child("ActiveDocument")?)?;
    doc.same_instance(&current.child("Document")?)?;
    if reading.end < reading.start
        || reading.start != current.position("Start")?
        || reading.end != current.position("End")?
        || reading.story != current.integer("StoryType")?
        || reading.selection_type != current.integer("Type")?
    {
        return Err(Failure::Changed);
    }
    Ok(reading)
}

#[derive(Default)]
pub(crate) struct Reading {
    name: Option<String>,
    start: u32,
    end: u32,
    story: i32,
    selection_type: i32,
    read_only: bool,
    protected: bool,
    tracking: bool,
    revisions: u32,
    fields: u32,
    controls: u32,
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
            (self.story != WD_MAIN_TEXT_STORY, "not-main-story"),
            (
                self.start != self.end || self.selection_type != WD_SELECTION_IP,
                "selection",
            ),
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
            selection_type: WD_SELECTION_IP,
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

#[cfg(test)]
mod automation_tests {
    use super::*;

    // A strict, read-only Word property tree. Unlisted properties fail,
    // including Name, FullName and Text.
    #[derive(Clone, Copy)]
    struct Window {
        object: &'static str,
        documents: i32,
        selection_type: i32,
        changed: bool,
    }

    impl Properties for Window {
        fn child(&self, key: &'static str) -> Result<Self, Failure> {
            let object = match (self.object, key) {
                ("app", "ActiveDocument") | ("Selection", "Document") => "doc",
                ("app", "Documents" | "Selection")
                | ("doc", "Revisions" | "Fields" | "ContentControls") => key,
                _ => return Err(Failure::InvalidValue),
            };
            Ok(Self { object, ..*self })
        }

        fn integer(&self, key: &'static str) -> Result<i32, Failure> {
            match (self.object, key) {
                ("Documents", "Count") => Ok(self.documents),
                ("doc", "ProtectionType") => Ok(-1),
                ("Selection", "Start" | "End") => Ok(42),
                ("Selection", "StoryType") => Ok(1),
                ("Selection", "Type") => Ok(self.selection_type),
                ("Revisions" | "Fields" | "ContentControls", "Count") => Ok(0),
                _ => Err(Failure::InvalidValue),
            }
        }

        fn flag(&self, key: &'static str) -> Result<bool, Failure> {
            match (self.object, key) {
                ("doc", "ReadOnly" | "TrackRevisions") => Ok(false),
                _ => Err(Failure::InvalidValue),
            }
        }

        fn name(&self) -> Result<String, Failure> {
            Err(Failure::InvalidValue)
        }

        fn same_instance(&self, other: &Self) -> Result<(), Failure> {
            if self.changed || self.object != other.object {
                return Err(Failure::Changed);
            }
            Ok(())
        }
    }

    fn active() -> Window {
        Window {
            object: "app",
            documents: 1,
            selection_type: 1,
            changed: false,
        }
    }

    #[test]
    fn no_window_or_different_selection_document_stops_the_read() {
        for (app, failure) in [
            (
                Window {
                    documents: 0,
                    ..active()
                },
                Failure::NoDocument,
            ),
            (
                Window {
                    changed: true,
                    ..active()
                },
                Failure::Changed,
            ),
            (
                Window {
                    documents: -1,
                    ..active()
                },
                Failure::InvalidValue,
            ),
        ] {
            assert_eq!(inspect(&app, false).err(), Some(failure));
        }
    }

    #[test]
    fn collapsed_shape_selection_is_not_a_text_insertion_point() -> Result<(), Failure> {
        let report = inspect(&active(), false)?.report();
        assert!(report.contains("start=42"));
        assert!(!report.contains("blocker="));
        assert_eq!(inspect(&active(), true).err(), Some(Failure::InvalidValue));
        let shape = Window {
            selection_type: 8,
            ..active()
        };
        assert!(
            inspect(&shape, false)?
                .report()
                .contains("blocker=selection")
        );
        Ok(())
    }
}
