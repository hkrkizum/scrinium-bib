//! Uncommitted editor state. Author counts remain as typed until validation.

use reference_citation::{
    editor::{Layout, Options},
    layout::{self, Layouts, Slot},
};
use std::{
    collections::{HashMap, VecDeque},
    sync::LazyLock,
};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

pub(super) fn label(key: &str) -> &'static str {
    static LABELS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    LABELS.get(key).copied().unwrap_or("?")
}

pub(super) const PAGE_RANGES: &[(&str, &str)] = &[
    ("", "range-auto"),
    ("expanded", "range-full"),
    ("minimal", "range-short"),
    ("minimal-two", "range-two"),
    ("chicago-15", "range-15"),
    ("chicago-16", "range-16"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Citation,
    List,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Field {
    Prefix,
    Suffix,
    Delimiter,
    Minimum,
    First,
}

#[derive(Clone)]
pub(super) enum Edit {
    Tab(Tab),
    Kind(&'static str),
    Sparse,
    Select(usize),
    Text(Field, String),
    Raise,
    Journal,
    Doi,
    Url,
    AllAuthors,
    Pages(&'static str),
    Add(&'static str),
    Move(isize),
    Delete,
    Standard,
    Reset,
    Undo,
}

#[derive(Clone, PartialEq, Eq)]
struct Data {
    options: Options,
    counts: [[String; 2]; 2],
    layouts: Layouts,
}

#[derive(Clone)]
pub(super) struct State {
    data: Data,
    pub(super) tab: Tab,
    pub(super) kind: &'static str,
    pub(super) index: usize,
}

impl State {
    pub(super) fn options(&self) -> &Options {
        &self.data.options
    }

    pub(super) fn layout(&self) -> &Layout {
        if self.tab == Tab::Citation {
            &self.options().citation
        } else {
            &self.options().bibliography
        }
    }

    pub(super) fn has_layout(&self, kind: &str) -> bool {
        self.data.layouts.contains_key(kind)
    }

    pub(super) fn slots(&self) -> &[Slot] {
        self.data
            .layouts
            .get(self.kind)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub(super) fn available(&self, field: &str) -> bool {
        self.slots().len() < layout::FIELDS.len()
            && layout::FIELDS.contains(&field)
            && !self.slots().iter().any(|slot| slot.field == field)
    }

    pub(super) fn text(&self, field: Field) -> Option<&str> {
        if self.tab == Tab::Custom {
            let slot = self.slots().get(self.index)?;
            return match field {
                Field::Prefix => Some(&slot.prefix),
                Field::Suffix => Some(&slot.suffix),
                _ => None,
            };
        }
        let layout = self.layout();
        let counts = &self.data.counts[usize::from(self.tab == Tab::List)];
        match field {
            Field::Prefix => Some(&layout.prefix),
            Field::Suffix => Some(&layout.suffix),
            Field::Delimiter => Some(&layout.delimiter),
            Field::Minimum if layout.authors => Some(&counts[0]),
            Field::First if layout.authors => Some(&counts[1]),
            _ => None,
        }
    }

    fn change(&mut self, edit: Edit) {
        match edit {
            Edit::Kind(kind) if layout::TYPES.contains(&kind) => {
                self.kind = kind;
                self.index = 0;
            }
            Edit::Select(i) if i < self.slots().len() => self.index = i,
            Edit::Add(field) if self.available(field) => {
                let slots = self.data.layouts.entry(self.kind.into()).or_default();
                self.index = slots.len();
                slots.push(Slot {
                    field: field.into(),
                    ..Slot::default()
                });
            }
            Edit::Standard => {
                self.data.layouts.remove(self.kind);
                self.index = 0;
            }
            _ => self.change_slot(edit),
        }
    }

    fn change_slot(&mut self, edit: Edit) {
        let Some(slots) = self.data.layouts.get_mut(self.kind) else {
            return;
        };
        let Some(slot) = slots.get_mut(self.index) else {
            return;
        };
        match edit {
            Edit::Text(Field::Prefix, value) => slot.prefix = value,
            Edit::Text(Field::Suffix, value) => slot.suffix = value,
            Edit::Move(offset) => {
                if let Some(next) = self
                    .index
                    .checked_add_signed(offset)
                    .filter(|&i| i < slots.len())
                {
                    slots.swap(self.index, next);
                    self.index = next;
                }
            }
            Edit::Delete => {
                slots.remove(self.index);
                self.index = self.index.min(slots.len().saturating_sub(1));
                if slots.is_empty() {
                    self.data.layouts.remove(self.kind);
                }
            }
            _ => {}
        }
    }

    fn change_options(&mut self, edit: Edit) {
        let options = &mut self.data.options;
        let layout = if self.tab == Tab::Citation {
            &mut options.citation
        } else {
            &mut options.bibliography
        };
        let counts = &mut self.data.counts[usize::from(self.tab == Tab::List)];
        match edit {
            Edit::Text(Field::Prefix, value) => layout.prefix = value,
            Edit::Text(Field::Suffix, value) => layout.suffix = value,
            Edit::Text(Field::Delimiter, value) => layout.delimiter = value,
            Edit::Text(Field::Minimum, value) if layout.authors => counts[0] = value,
            Edit::Text(Field::First, value) if layout.authors => counts[1] = value,
            Edit::AllAuthors if layout.authors => *counts = ["0".into(), "0".into()],
            Edit::Raise => layout.superscript = !layout.superscript,
            Edit::Journal => options.journal_short = !options.journal_short,
            Edit::Pages(code) => options.page_range = code.into(),
            Edit::Doi => options.doi = options.doi.map(|value| !value),
            Edit::Url => options.url = options.url.map(|value| !value),
            _ => {}
        }
    }

    pub(super) fn values(&self) -> Result<(Options, Layouts), String> {
        Ok((self.validated_options()?, self.data.layouts.clone()))
    }

    pub(super) fn validated_options(&self) -> Result<Options, String> {
        let invalid =
            |value: &String| value.chars().count() > 64 || value.chars().any(char::is_control);
        let mut options = self.options().clone();
        for (i, (section, target)) in [
            ("citation", &mut options.citation),
            ("list", &mut options.bibliography),
        ]
        .into_iter()
        .enumerate()
        {
            let err = |problem| format!("{}  {}", label(section), label(problem));
            if [&target.prefix, &target.suffix, &target.delimiter]
                .into_iter()
                .any(invalid)
            {
                return Err(err("bad-text"));
            }
            if target.authors {
                let parse = |raw: &str| raw.trim().parse::<u32>().map_err(|_| err("bad-names"));
                let [min, first] = &self.data.counts[i];
                let (min, first) = (parse(min)?, parse(first)?);
                if (min, first) != (0, 0)
                    && (!(2..=9999).contains(&min) || !(1..min).contains(&first))
                {
                    return Err(err("bad-names"));
                }
                target.et_al_min = min;
                target.et_al_use_first = first;
            }
        }
        layout::validate(&self.data.layouts).map_err(|_| {
            for (kind, slots) in &self.data.layouts {
                if let Some(slot) = slots
                    .iter()
                    .find(|s| invalid(&s.prefix) || invalid(&s.suffix))
                {
                    return format!(
                        "{} / {}  {}",
                        label(kind),
                        label(&slot.field),
                        label("bad-custom")
                    );
                }
            }
            label("bad-custom").into()
        })?;
        Ok(options)
    }
}

pub(super) struct History {
    opened: Data,
    pub(super) current: State,
    sparse: bool,
    undo: VecDeque<State>,
    pub(super) typing: Option<Field>,
}

impl History {
    pub(super) fn new(options: Options, layouts: Layouts) -> Self {
        let counts = [&options.citation, &options.bibliography].map(|layout| {
            [
                layout.et_al_min.to_string(),
                layout.et_al_use_first.to_string(),
            ]
        });
        let kind = layout::TYPES
            .iter()
            .copied()
            .find(|&k| layouts.contains_key(k))
            .unwrap_or("article-journal");
        let opened = Data {
            options,
            counts,
            layouts,
        };
        Self {
            current: State {
                data: opened.clone(),
                tab: Tab::Citation,
                kind,
                index: 0,
            },
            opened,
            sparse: false,
            undo: VecDeque::new(),
            typing: None,
        }
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub(super) fn changed(&self) -> bool {
        self.current.data != self.opened
    }

    pub(super) fn example(&self) -> Option<super::Example> {
        let state = &self.current;
        (state.tab == Tab::Custom).then_some(super::Example {
            kind: state.kind,
            sparse: self.sparse,
        })
    }

    // Only a change to the style itself belongs on the undo stack.
    pub(super) fn edit(&mut self, edit: Edit) -> bool {
        if let Edit::Text(field, value) = &edit
            && self.current.text(*field) == Some(value)
        {
            return false;
        }
        let prior = self.typing.take();
        if matches!(edit, Edit::Undo) {
            let Some(previous) = self.undo.pop_back() else {
                return false;
            };
            self.current = previous;
            return true;
        }
        let before = self.current.clone();
        if let Edit::Text(field, _) = &edit {
            self.typing = Some(*field);
        }
        match edit {
            Edit::Tab(tab) => self.current.tab = tab,
            Edit::Sparse if self.current.tab == Tab::Custom => self.sparse = !self.sparse,
            Edit::Reset => {
                self.current.index = 0;
                self.current.data = self.opened.clone();
            }
            edit if self.current.tab == Tab::Custom => self.current.change(edit),
            edit => self.current.change_options(edit),
        }
        if self.current.data == before.data {
            return false;
        }
        if prior.is_none() || prior != self.typing {
            if self.undo.len() >= 40 {
                self.undo.pop_front();
            }
            self.undo.push_back(before);
        }
        true
    }
}
