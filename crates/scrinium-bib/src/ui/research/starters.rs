//! Template labels are resolved once, when the user creates a project.
use super::FieldKind::{Date, Number, Single, Text};
use super::*;

pub(super) struct Starter {
    pub name: &'static str,
    fields: &'static [(&'static str, FieldKind)],
}

pub(super) const STARTERS: [Starter; 7] = [
    Starter {
        name: "free",
        fields: &[
            ("question", Text),
            ("insight", Text),
            ("quote", Text),
            ("notes", Text),
        ],
    },
    Starter {
        name: "narrative",
        fields: &[
            ("topic", Text),
            ("claim", Text),
            ("support", Single),
            ("theme", Text),
        ],
    },
    Starter {
        name: "scoping",
        fields: &[
            ("population", Text),
            ("concept", Text),
            ("context", Text),
            ("design", Text),
        ],
    },
    Starter {
        name: "systematic",
        fields: &[
            ("criteria", Text),
            ("design", Text),
            ("sample", Number),
            ("outcome", Text),
            ("bias", Text),
        ],
    },
    Starter {
        name: "meta",
        fields: &[
            ("arm", Text),
            ("outcome", Text),
            ("timepoint", Text),
            ("sample", Number),
            ("effect", Number),
            ("variance", Number),
            ("ci", Text),
            ("units", Text),
        ],
    },
    Starter {
        name: "club",
        fields: &[
            ("date", Date),
            ("presenter", Text),
            ("summary", Text),
            ("appraisal", Text),
            ("discussion", Text),
        ],
    },
    Starter {
        name: "planning",
        fields: &[
            ("question", Text),
            ("known", Text),
            ("gap", Text),
            ("method", Text),
            ("relevance", Text),
        ],
    },
];

impl Starter {
    pub(super) fn definitions(&self) -> (Vec<FieldSpec>, Vec<ViewSpec>) {
        let fields: Vec<_> = self
            .fields
            .iter()
            .enumerate()
            .map(|(index, &(key, kind))| {
                let mut field = FieldSpec::new(t(key), kind);
                field.position = index as u32;
                if key == "sample" {
                    field.unit = t("people").into();
                }
                if key == "support" {
                    field.choices = ["supports", "opposes", "unclear"]
                        .map(|s| t(s).to_string())
                        .to_vec();
                }
                field
            })
            .collect();
        let views = [
            ("table", ViewKind::Table),
            ("board", ViewKind::Board),
            ("matrix", ViewKind::Matrix),
        ]
        .into_iter()
        .map(|(label, kind)| {
            let mut view = ViewSpec::new(t(label), kind);
            if kind == ViewKind::Board {
                view.group = Some(Column::Decision);
            }
            view.columns
                .extend((0..fields.len()).map(|i| (Column::Field(FieldId(i as i64)), 174)));
            view
        })
        .collect();
        (fields, views)
    }
}
