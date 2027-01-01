//! Searchable PDF text across line wraps and independent page columns.

fn cjk(ch: char) -> bool {
    matches!(ch, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

/// How a grapheme affects the folded search text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Consume whitespace or a soft hyphen without emitting it.
    Skip,
    /// Append the current cluster without a space.
    Append,
    /// First emit a space starting at the given raw character offset.
    Space(usize),
    /// Join a hyphenated word by removing the preceding literal hyphen.
    RemoveHyphen,
}

/// Line-break state for one search term or extracted PDF page.
#[derive(Default)]
pub struct Flow {
    space: Option<usize>,
    newline: bool,
    soft: bool,
    join: bool,
}

impl Flow {
    /// Search both the literal and joined spellings when a page contains line wraps.
    pub fn new(join: bool) -> Self {
        Self {
            join,
            ..Self::default()
        }
    }

    /// Decide on spacing before this grapheme. Compute its normalized initial
    /// only at a potential CJK line break.
    pub fn visit(
        &mut self,
        start: usize,
        ch: char,
        previous: Option<char>,
        normalized: impl FnOnce() -> Option<char>,
    ) -> Segment {
        if ch == '\u{c}' {
            *self = Self::new(self.join);
            return Segment::Append;
        }
        if ch.is_whitespace() {
            if previous.is_some_and(|c| c != '\u{c}') {
                self.space.get_or_insert(start);
                self.newline |= matches!(ch, '\n' | '\r');
            }
            return Segment::Skip;
        }
        if ch == '\u{ad}' {
            self.soft = true;
            return Segment::Skip;
        }
        let soft = std::mem::take(&mut self.soft);
        let Some(from) = self.space.take() else {
            return Segment::Append;
        };
        if !std::mem::take(&mut self.newline) {
            return Segment::Space(from);
        }
        if previous == Some('-') && ch.is_alphabetic() {
            return if self.join {
                Segment::RemoveHyphen
            } else {
                Segment::Append
            };
        }
        if soft || (previous.is_some_and(cjk) && normalized().is_some_and(cjk)) {
            Segment::Append
        } else {
            Segment::Space(from)
        }
    }
}

/// Only a literal hyphen and line break warrant a second search projection.
pub fn needs_joined(page: &str) -> bool {
    page.contains('-') && page.contains(['\n', '\r'])
}
