// Render only a small page, but filter the full comparison, including the
// candidate settings for byte-identical output. Indices refer to the source
// rows and never to the position within a filtered page.
#[derive(Default)]
pub(crate) struct Listing {
    rows: Vec<String>,
    matches: Vec<usize>,
    start: usize,
}

impl Listing {
    pub(crate) const PAGE: usize = 10;

    pub(crate) fn start(&self) -> usize {
        self.start
    }

    pub(crate) fn total(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn previous(&mut self) {
        self.start = self.start.saturating_sub(Self::PAGE);
    }

    pub(crate) fn new(mut options: Vec<String>, report: &str) -> Self {
        options.extend(report.lines().map(str::to_owned));
        Self {
            matches: (0..options.len()).collect(),
            rows: options,
            start: 0,
        }
    }

    pub(crate) fn filter(&mut self, text: &str) {
        let query = text.to_lowercase();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        self.matches.clear();
        self.start = 0;
        for (index, row) in self.rows.iter().enumerate() {
            if !terms.is_empty() {
                let text = row.to_lowercase();
                if !terms.iter().all(|term| text.contains(term)) {
                    continue;
                }
            }
            self.matches.push(index);
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.matches.len()
    }

    pub(crate) fn visible(&self) -> impl Iterator<Item = (usize, &str)> {
        self.matches
            .iter()
            .skip(self.start)
            .take(Self::PAGE)
            .map(|&i| (i, self.rows[i].as_str()))
    }

    pub(crate) fn advance(&mut self) -> bool {
        if self.start + Self::PAGE >= self.count() {
            return false;
        }
        self.start += Self::PAGE;
        true
    }
}
