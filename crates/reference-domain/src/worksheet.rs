//! Typed, project-specific observations. Layouts contain no copies of the data.
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use crate::{
    citation_token,
    public_link::has_credentials,
    research::{Decision, ProjectId, ReportId, ResearchAction, ResearchEvent, ResearchRow},
};

/// Stable field identity. New project templates address fields by zero-based index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(pub i64);

/// Stable saved layout identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(pub i64);

/// Explicit unknowns are observations, distinct from a cleared cell and a zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Cell {
    /// No observation has been entered or the observation was cleared.
    #[default]
    Empty,
    /// An applicable measurement was not reported.
    Missing,
    /// The question does not apply to this report.
    NotApplicable,
    /// The original representation, checked against its field.
    Value(String),
}

/// Sparse values for one research project. An absent key denotes an empty cell.
pub type Cells = BTreeMap<(ReportId, FieldId), Cell>;

/// Revisions of values and their sources. Cleared cells keep their revision.
pub type Revisions = BTreeMap<(ReportId, FieldId), i64>;

/// The exact state a user saw. The default is a cell that was never written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observation {
    /// The observation before editing, including explicit non-value states.
    pub value: Cell,
    /// A change to the value or its evidence invalidates this revision.
    pub revision: i64,
}

impl Observation {
    /// Read a cell and its revision from the same project snapshot.
    pub fn read(cells: &Cells, revisions: &Revisions, report: ReportId, field: FieldId) -> Self {
        let key = (report, field);
        Self {
            value: cells.get(&key).cloned().unwrap_or_default(),
            revision: revisions.get(&key).copied().unwrap_or_default(),
        }
    }
}

/// Rules for editing and comparing nonempty values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Free text, including line breaks.
    Text,
    /// A finite decimal or scientific notation.
    Number,
    /// One of the declared labels.
    Single,
    /// Comma-delimited distinct labels.
    Multiple,
    /// Gregorian calendar date in YYYY-MM-DD form.
    Date,
    /// A literal true or false.
    Check,
    /// An HTTP(S) link without apparent credentials.
    Url,
    /// The public citation ID of a work in this library.
    Reference,
}

/// User-editable field metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    /// Unique display name within the project.
    pub name: String,
    /// Rules for stored values.
    pub kind: FieldKind,
    /// Optional display unit. Changes never rescale observations.
    pub unit: String,
    /// Allowed labels for a choice field, in user order.
    pub choices: Vec<String>,
    /// Optional multiline guidance.
    pub description: String,
    /// Default ordering, with creation order breaking ties.
    pub position: u32,
    /// Omit this field from every layout without discarding its values.
    pub hidden: bool,
}

/// A persisted field and its concurrency token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Owning project.
    pub project: ProjectId,
    /// Stable identity, independent of names and positions.
    pub id: FieldId,
    /// Saved definition.
    pub spec: FieldSpec,
    /// Version of the definition, independent of changes to cells.
    pub revision: i64,
}

pub(super) fn short(value: &str) -> bool {
    value.len() <= 512 && value == value.trim() && !value.chars().any(char::is_control)
}

pub(super) fn text(value: &str) -> bool {
    value.len() <= 16_384
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

pub(super) fn date(value: &str) -> bool {
    let s = value.as_bytes();
    if s.len() != 10
        || s[4] != b'-'
        || s[7] != b'-'
        || !s
            .iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
    {
        return false;
    }
    let digits = |part: &[u8]| part.iter().fold(0u32, |n, d| n * 10 + u32::from(d - b'0'));
    let year = digits(&s[..4]);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match digits(&s[5..7]) {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    year > 0 && (1..=days).contains(&digits(&s[8..]))
}

fn url(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || value.contains(['\\', '<', '>', '"'])
        || value.chars().any(char::is_whitespace)
        || has_credentials(value)
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.starts_with('[') {
        return authority.parse::<std::net::SocketAddrV6>().is_ok()
            || authority
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .is_some_and(|s| s.parse::<std::net::Ipv6Addr>().is_ok());
    }
    let host = match authority.split_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        Some(_) => return false,
        None => authority,
    };
    host.trim_end_matches('.').split('.').all(|part| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.chars().all(|c| c.is_alphanumeric() || c == '-')
    })
}

impl FieldSpec {
    /// Start a visible field. Supply choices before saving a selection field.
    pub fn new(name: &str, kind: FieldKind) -> Self {
        Self {
            name: name.trim().into(),
            kind,
            unit: String::new(),
            choices: Vec::new(),
            description: String::new(),
            position: 0,
            hidden: false,
        }
    }

    /// Check names, label syntax and type-specific options.
    pub fn is_valid(&self) -> bool {
        let selection = matches!(self.kind, FieldKind::Single | FieldKind::Multiple);
        let mut labels = BTreeSet::new();
        !self.name.is_empty()
            && short(&self.name)
            && short(&self.unit)
            && text(&self.description)
            && selection == !self.choices.is_empty()
            && self.choices.len() <= 512
            && self.choices.iter().all(|choice| {
                !choice.is_empty()
                    && short(choice)
                    && !choice.contains(',')
                    && labels.insert(choice)
            })
    }

    /// Validate the exact stored value, including conversions during type changes.
    /// Library reference existence is checked separately within the write transaction.
    pub fn accepts(&self, cell: &Cell) -> bool {
        let Cell::Value(value) = cell else {
            return true;
        };
        if !text(value) || value.trim().is_empty() {
            return false;
        }
        match self.kind {
            FieldKind::Text => true,
            FieldKind::Number => value.parse::<f64>().is_ok_and(|n| {
                // Do not silently turn an underflowing measurement into zero.
                n.is_finite()
                    && (n != 0.0
                        || !value
                            .split(['e', 'E'])
                            .next()
                            .unwrap_or_default()
                            .contains(['1', '2', '3', '4', '5', '6', '7', '8', '9']))
            }),
            FieldKind::Single => self.choices.contains(value),
            FieldKind::Multiple => {
                let mut seen = BTreeSet::new();
                value
                    .split(',')
                    .map(str::trim)
                    .all(|v| seen.insert(v) && self.choices.iter().any(|c| c == v))
            }
            FieldKind::Date => date(value),
            FieldKind::Check => matches!(value.as_str(), "true" | "false"),
            FieldKind::Url => url(value),
            FieldKind::Reference => citation_token(value).is_some(),
        }
    }
}

/// One source of values shared by layouts, filters and sort keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Column {
    /// Current library title.
    Title,
    /// Current publication year.
    Year,
    /// Project-local screening decision.
    Decision,
    /// Value entered for a field.
    Field(FieldId),
}

impl Column {
    /// Group with the same type-aware equality used for sorting a view.
    pub fn same_group(
        self,
        a: &ResearchRow,
        b: &ResearchRow,
        fields: &[Field],
        cells: &Cells,
    ) -> bool {
        self.order(a, b, cells, self.is_numeric(fields)) == Ordering::Equal
    }

    fn is_numeric(self, fields: &[Field]) -> bool {
        fields
            .iter()
            .any(|f| self == Column::Field(f.id) && f.spec.kind == FieldKind::Number)
    }

    fn order(self, a: &ResearchRow, b: &ResearchRow, cells: &Cells, numeric: bool) -> Ordering {
        match self {
            Column::Title => a.title.cmp(&b.title),
            Column::Year => a.year.cmp(&b.year),
            Column::Decision => self.display(a, cells).cmp(&self.display(b, cells)),
            Column::Field(id) => compare(
                cells.get(&(a.latest.report, id)),
                cells.get(&(b.latest.report, id)),
                numeric,
            ),
        }
    }

    /// Canonical representation for display and grouping.
    pub fn display(self, row: &ResearchRow, cells: &Cells) -> String {
        match self {
            Self::Title => row.title.clone(),
            Self::Year => row.year.map(|y| y.to_string()).unwrap_or_default(),
            Self::Decision => match &row.latest.action {
                ResearchAction::Joined => "unreviewed",
                ResearchAction::Removed => "removed",
                ResearchAction::Screened(a) => match a.decision() {
                    Decision::Include => "include",
                    Decision::Exclude => "exclude",
                    Decision::Hold => "hold",
                },
            }
            .into(),
            Self::Field(id) => match cells.get(&(row.latest.report, id)) {
                Some(Cell::Value(raw)) => raw.clone(),
                Some(Cell::Missing) => "missing".into(),
                Some(Cell::NotApplicable) => "n/a".into(),
                _ => String::new(),
            },
        }
    }
}

/// Non-textual states of a single observation, independent of display language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    /// An observation has not been made or was cleared.
    Empty,
    /// An explicit unknown measurement.
    Missing,
    /// The question does not apply to this report.
    NotApplicable,
    /// A typed checkbox, distinct from the words "true" and "false" in text.
    Check(bool),
}

impl CellState {
    fn matches(self, value: Option<&Cell>) -> bool {
        match self {
            Self::Empty => matches!(value, None | Some(Cell::Empty)),
            Self::Missing => value == Some(&Cell::Missing),
            Self::NotApplicable => value == Some(&Cell::NotApplicable),
            Self::Check(checked) => {
                matches!(value, Some(Cell::Value(v)) if v == if checked { "true" } else { "false" })
            }
        }
    }
}

/// An exact predicate applied in addition to a view's free-text substring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// No primary assessment for the current membership.
    Unreviewed,
    /// A particular first-pass outcome.
    Decision(Decision),
    /// A typed condition on a specific field.
    Cell(FieldId, CellState),
}

impl Condition {
    /// The source column, even if no rows are visible.
    pub fn column(self) -> Column {
        match self {
            Self::Unreviewed | Self::Decision(_) => Column::Decision,
            Self::Cell(id, _) => Column::Field(id),
        }
    }

    fn matches(self, row: &ResearchRow, cells: &Cells) -> bool {
        match self {
            Self::Unreviewed => row.latest.action == ResearchAction::Joined,
            Self::Decision(value) => {
                matches!(&row.latest.action, ResearchAction::Screened(a) if a.decision() == value)
            }
            Self::Cell(id, state) => state.matches(cells.get(&(row.latest.report, id))),
        }
    }
}

/// Supported worksheet layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    /// Editable report rows.
    Table,
    /// Progress groups.
    Board,
    /// Comparison across reports.
    Matrix,
    /// Overview and aggregates.
    Dashboard,
    /// Bibliographic summaries and PDF thumbnails.
    Gallery,
    /// Relationships with provenance.
    Network,
    /// Two-dimensional exploration of the visible set.
    Map,
    /// Proposed themes pending manual confirmation.
    Themes,
    /// Potential overlap, never an automatic merge.
    Duplicates,
    /// Reading order suggested by manual decisions.
    Priority,
}

/// A reusable presentation of the project's observations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewSpec {
    /// Unique layout name within one project.
    pub name: String,
    /// Presentation style.
    pub kind: ViewKind,
    /// Ordered columns with logical pixel widths. The title is mandatory.
    pub columns: Vec<(Column, u16)>,
    /// Case-insensitive substring of visible text, numbers and dates.
    pub filter: String,
    /// Optional exact decision or cell state, independent of presentation.
    pub condition: Option<Condition>,
    /// Priority order and direction. True means descending.
    pub sort: Vec<(Column, bool)>,
    /// Primary grouping, applied before sort keys.
    pub group: Option<Column>,
}

/// A persisted layout and its concurrency token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// Owning project.
    pub project: ProjectId,
    /// Stable layout identity.
    pub id: ViewId,
    /// Saved layout.
    pub spec: ViewSpec,
    /// Version to compare before updating or deleting.
    pub revision: i64,
}

impl ViewSpec {
    /// Start with the three built-in columns in their default order.
    pub fn new(name: &str, kind: ViewKind) -> Self {
        Self {
            name: name.trim().into(),
            kind,
            columns: vec![
                (Column::Title, 320),
                (Column::Year, 90),
                (Column::Decision, 130),
            ],
            filter: String::new(),
            condition: None,
            sort: Vec::new(),
            group: None,
        }
    }

    /// Add a newly created worksheet field using the shared initial width.
    pub fn add_field(&mut self, id: FieldId) {
        self.columns.push((Column::Field(id), 160));
    }

    /// Resolve zero-based template slots exactly once against newly saved fields.
    pub fn bind_fields(mut self, fields: &[Field]) -> Option<Self> {
        let resolve = |id: FieldId| -> Option<FieldId> {
            let index = usize::try_from(id.0).ok()?;
            Some(fields.get(index)?.id)
        };
        if let Some(Condition::Cell(id, _)) = &mut self.condition {
            *id = resolve(*id)?;
        }
        for col in self
            .columns
            .iter_mut()
            .map(|(c, _)| c)
            .chain(self.sort.iter_mut().map(|(c, _)| c))
            .chain(self.group.iter_mut())
        {
            if let Column::Field(id) = col {
                *id = resolve(*id)?;
            }
        }
        Some(self)
    }

    /// Check identity, widths and optional sort/group references in this project.
    pub fn is_valid(&self, fields: &[Field]) -> bool {
        let valid = |col: Column| match col {
            Column::Field(id) => fields.iter().any(|f| f.id == id),
            _ => true,
        };
        let mut columns = BTreeSet::new();
        let mut sort = BTreeSet::new();
        !self.name.is_empty()
            && short(&self.name)
            && text(&self.filter)
            && self.columns.iter().all(|&(col, width)| {
                valid(col) && (40..=2000).contains(&width) && columns.insert(col)
            })
            && columns.contains(&Column::Title)
            && self.condition.is_none_or(|condition| {
                columns.contains(&condition.column())
                    && match condition {
                        Condition::Cell(id, CellState::Check(_)) => fields
                            .iter()
                            .any(|f| f.id == id && f.spec.kind == FieldKind::Check),
                        _ => true,
                    }
            })
            && self
                .sort
                .iter()
                .all(|&(col, _)| valid(col) && sort.insert(col))
            && self.group.is_none_or(valid)
    }

    /// Apply the saved filter, grouping and multi-key order to one project's rows.
    /// Sort the complete selection before slicing it for display.
    pub fn apply(&self, rows: &mut Vec<ResearchRow>, fields: &[Field], cells: &Cells) {
        let shown_fields: BTreeMap<_, _> = fields
            .iter()
            .filter(|f| !f.spec.hidden)
            .map(|f| (f.id, f.spec.kind))
            .collect();
        let visible = |col: Column| match col {
            Column::Field(id) => shown_fields.contains_key(&id),
            _ => true,
        };
        if let Some(condition) = self.condition {
            // A hidden field cannot broaden the selection or leak an observation.
            if !visible(condition.column()) || !self.is_valid(fields) {
                rows.clear();
                return;
            }
            rows.retain(|row| condition.matches(row, cells));
        }
        let filter = self.filter.trim().to_lowercase();
        if !filter.is_empty() {
            let columns = self
                .columns
                .iter()
                .filter_map(|&(c, _)| match c {
                    Column::Decision => None,
                    Column::Field(id)
                        if !visible(c) || shown_fields.get(&id) == Some(&FieldKind::Check) =>
                    {
                        None
                    }
                    _ => Some(c),
                })
                .collect::<Vec<_>>();
            rows.retain(|row| {
                columns.iter().any(|c| match *c {
                    Column::Field(id) => matches!(cells.get(&(row.latest.report, id)), Some(Cell::Value(v)) if v.to_lowercase().contains(&filter)),
                    _ => c.display(row, cells).to_lowercase().contains(&filter),
                })
            });
        }
        let keys: Vec<_> = self
            .group
            .filter(|&c| visible(c))
            .or_else(|| (self.kind == ViewKind::Board).then_some(Column::Decision))
            .map(|c| (c, false))
            .into_iter()
            .chain(self.sort.iter().copied())
            .filter(|&(c, _)| visible(c))
            .map(|(col, desc)| (col, desc, col.is_numeric(fields)))
            .collect();
        rows.sort_unstable_by(|a, b| {
            for &(col, desc, numeric) in &keys {
                let order = col.order(a, b, cells, numeric);
                if order != Ordering::Equal {
                    return if desc { order.reverse() } else { order };
                }
            }
            a.latest.report.cmp(&b.latest.report)
        });
    }
}

fn compare(a: Option<&Cell>, b: Option<&Cell>, numeric: bool) -> Ordering {
    let rank = |v: Option<&Cell>| match v {
        Some(Cell::Value(_)) => 0,
        Some(Cell::Missing) => 1,
        Some(Cell::NotApplicable) => 2,
        _ => 3,
    };
    if let (Some(Cell::Value(left)), Some(Cell::Value(right))) = (a, b) {
        if numeric && let (Ok(x), Ok(y)) = (left.parse::<f64>(), right.parse::<f64>()) {
            return x.total_cmp(&y);
        }
        left.cmp(right)
    } else {
        rank(a).cmp(&rank(b))
    }
}

/// A confirmed physical page or selection on an exact document version.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    /// Stable attachment identity, independent of file location.
    pub attachment_id: i64,
    /// SHA-256 of the PDF used during extraction.
    pub sha256: String,
    /// One-based physical page.
    pub page: usize,
    /// Optional printed label, including supplements and roman numerals.
    pub printed_page: Option<String>,
    /// Half-open scalar positions on the raw page, absent for manual notes.
    pub range: Option<std::ops::Range<usize>>,
    /// Verbatim selection, possibly empty for page-only evidence.
    pub quote: String,
    /// Optional normalized rectangle in left, top, right, bottom order.
    pub bounds: Option<[f32; 4]>,
}

impl Evidence {
    /// A viewer selection may precede indexing. Once indexed, require the
    /// physical page and any selected Unicode scalars to match the evidence.
    pub fn matches_page(&self, indexed: Option<(usize, Option<&str>)>) -> bool {
        let Some((count, page)) = indexed else {
            return true;
        };
        if count > 0 && self.page > count {
            return false;
        }
        self.range.as_ref().is_none_or(|r| {
            page.is_some_and(|raw| {
                raw.chars()
                    .skip(r.start)
                    .take(r.len())
                    .eq(self.quote.chars())
            })
        })
    }

    /// Reject invalid or incomplete positions before changing an observation.
    pub fn valid(&self) -> bool {
        self.attachment_id > 0
            && (1..=u32::MAX as usize).contains(&self.page)
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && self.printed_page.as_deref().is_none_or(|label| {
                !label.trim().is_empty()
                    && label.len() <= 512
                    && !label.chars().any(char::is_control)
            })
            && self.quote.len() <= 1_048_576
            && !self.quote.contains('\0')
            && self.range.as_ref().is_none_or(|r| {
                !r.is_empty()
                    && r.end <= u32::MAX as usize
                    && r.len() == self.quote.chars().count()
                    && !self.quote.trim().is_empty()
            })
            && self.bounds.is_none_or(|b| {
                b.iter().all(|v| (0.0..=1.0).contains(v)) && b[0] < b[2] && b[1] < b[3]
            })
    }
}

/// A saved source remains readable when its linked file disappears.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedEvidence {
    /// Field containing the supported observation.
    pub field: FieldId,
    /// Original source coordinates and quote.
    pub source: Evidence,
    /// Attachment label at confirmation time.
    pub name: String,
    /// Recheck the source before offering navigation or highlighting.
    pub stale: bool,
}

/// A reviewed label and the exact observations it may fill.
pub struct ThemeEdit<'a> {
    /// Previously seen destination field, if any.
    pub field: Option<&'a Field>,
    /// Name to use for a new text field.
    pub name: &'a str,
    /// Confirmed members of the proposed group.
    pub members: &'a [ResearchEvent],
    /// User-supplied label.
    pub label: &'a str,
    /// Expected revisions including cleared values.
    pub revisions: &'a Revisions,
}

impl ThemeEdit<'_> {
    /// Validate the selection and the optional existing destination.
    pub fn valid_for(&self, project: ProjectId) -> bool {
        !self.members.is_empty()
            && !self.label.trim().is_empty()
            && self.field.is_none_or(|f| {
                f.project == project && f.spec.kind == FieldKind::Text && !f.spec.hidden
            })
    }

    /// A new theme always uses a text field.
    pub fn new_field(&self) -> FieldSpec {
        FieldSpec::new(self.name.trim(), FieldKind::Text)
    }

    /// Themes can only be assigned to cells that were empty at the reviewed revision.
    pub fn change(&self, report: ReportId, field: FieldId) -> (Observation, Cell) {
        let expected = Observation {
            value: Cell::Empty,
            revision: self
                .revisions
                .get(&(report, field))
                .copied()
                .unwrap_or_default(),
        };
        (expected, Cell::Value(self.label.trim().into()))
    }
}
