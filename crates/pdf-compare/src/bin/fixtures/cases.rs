//! Source strings and layout in PDF points. The search oracle never reads a PDF.
use pdf_compare::Result;

pub(super) enum Artwork {
    Latin,
    Japanese,
    Plots,
    Scan,
}

pub(super) struct Case {
    pub(super) name: &'static str,
    pub(super) queries: &'static [&'static str],
    pub(super) pages: Vec<Vec<Line>>,
    pub(super) artwork: Artwork,
}

pub(super) struct Line {
    pub(super) x: i16,
    pub(super) y: i16,
    pub(super) runs: Vec<Run>,
}

pub(super) struct Run {
    pub(super) text: String,
    pub(super) size: u8,
    pub(super) rise: i8,
}

impl Run {
    fn new(text: impl Into<String>, size: u8, rise: i8) -> Self {
        Self {
            text: text.into(),
            size,
            rise,
        }
    }
}

fn line(x: i16, y: i16, text: impl Into<String>, size: u8) -> Line {
    Line {
        x,
        y,
        runs: vec![Run::new(text, size, 0)],
    }
}

impl Case {
    /// Form the exact first-page transcript before shaping or encoding any text.
    pub(super) fn oracle(&self) -> Result<String> {
        let mut output = String::new();
        for line in self.pages.first().ok_or("missing first page")? {
            for run in &line.runs {
                output.push_str(&run.text);
            }
            output.push('\n');
        }
        for term in self.queries {
            if output.matches(term).count() != 1 {
                return Err(format!("missing or ambiguous query in {}: {term}", self.name).into());
            }
        }
        Ok(output)
    }
}

pub(super) fn english() -> Case {
    let pages = (1..=12)
        .map(|number| {
            let mut lines = vec![line(46, 736, "Seasonal patterns in a model watershed", 22)];
            for row in 0..36 {
                let site = (number - 1) * 36 + row + 1;
                lines.push(line(
                    46,
                    695 - row * 17,
                    format!(
                        "Station {site:03}: streamflow increased by {} percent after rainfall.",
                        site % 7 + 2
                    ),
                    11,
                ));
            }
            lines.push(line(
                46,
                50,
                format!("Simulated observations     Page {number} of 12"),
                11,
            ));
            lines
        })
        .collect();
    Case {
        name: "english",
        queries: &["watershed", "Station 018", "Page 1 of 12"],
        pages,
        artwork: Artwork::Latin,
    }
}

fn japanese() -> Case {
    let mut lines = vec![
        line(
            46,
            736,
            "\u{5b63}\u{7bc0}\u{5909}\u{5316}\u{3068}\u{6e56}\u{6cbc}\u{306e}\u{900f}\u{660e}\u{5ea6}",
            22,
        ),
        line(
            46,
            691,
            concat!(
                "\u{8981}\u{65e8}\u{3000}\u{964d}\u{96e8}\u{5f8c}\u{306e}\u{6c34}\u{8cea}\u{5909}\u{5316}\u{3092}",
                "\u{8abf}\u{3079}\u{308b}\u{305f}\u{3081}\u{ff0c}\u{89b3}\u{6e2c}\u{5730}\u{70b9}\u{3054}\u{3068}",
                "\u{306e}\u{5024}\u{3092}\u{6bd4}\u{8f03}\u{3057}\u{305f}\u{3002}"
            ),
            13,
        ),
    ];
    for row in 0..24 {
        lines.push(line(46, 642 - row * 23, format!(concat!(
            "\u{5730}\u{70b9}{:02}\u{3000}\u{6c34}\u{6df1}\u{306f}{}\u{30e1}\u{30fc}\u{30c8}\u{30eb}\u{3067}\u{ff0c}",
            "\u{5348}\u{524d}\u{4e2d}\u{306b}\u{6c34}\u{6e29}\u{3092}\u{6e2c}\u{5b9a}\u{3057}\u{305f}\u{3002}"
        ), row + 1, row + 3), 12));
    }
    lines.push(line(
        46,
        50,
        concat!(
            "\u{56f3}\u{8868}\u{306e}\u{6570}\u{5024}\u{306f}\u{3059}\u{3079}\u{3066}",
            "\u{67b6}\u{7a7a}\u{306e}\u{3082}\u{306e}\u{3067}\u{3059}\u{3002}"
        ),
        11,
    ));
    Case {
        name: "japanese",
        queries: &[
            "\u{6e56}\u{6cbc}\u{306e}\u{900f}\u{660e}\u{5ea6}",
            "\u{964d}\u{96e8}\u{5f8c}",
            "\u{5730}\u{70b9}18",
            "\u{67b6}\u{7a7a}",
        ],
        pages: vec![lines],
        artwork: Artwork::Japanese,
    }
}

pub(super) fn formula() -> Case {
    let mut lines = vec![
        line(46, 736, "A discrete diffusion model", 22),
        line(
            46,
            681,
            "Regression coefficients: \u{03b1} = 0.45, \u{03b2} = 0.22, \u{03b3} = 0.08",
            15,
        ),
        line(
            46,
            635,
            "Flux: \u{0394}Q = \u{03bb} \u{222b} f(t) dt   \u{2219}   0 \u{2264} t \u{2264} \u{03c0}",
            15,
        ),
    ];
    for row in 0..18 {
        lines.push(Line {
            x: 46,
            y: 580 - row * 27,
            runs: vec![
                Run::new(format!("Step {:02}     C", row + 1), 14, 0),
                Run::new("n", 9, -4),
                Run::new(" = x", 14, 0),
                Run::new("2", 9, 6),
                Run::new(" + \u{03b4}", 14, 0),
            ],
        });
    }
    Case {
        name: "formula",
        queries: &["diffusion", "\u{03b1}", "\u{0394}Q", "\u{03c0}", "Step 15"],
        pages: vec![lines],
        artwork: Artwork::Latin,
    }
}

pub(super) fn columns() -> Case {
    let mut lines = vec![line(40, 736, "Two independent observation periods", 22)];
    for (x, heading, name) in [(40, "Methods", "North"), (316, "Results", "South")] {
        lines.push(line(x, 694, heading, 16));
        for row in 0..40 {
            lines.push(line(
                x,
                662 - row * 15,
                format!("{name} {:02}   Counts at the forest boundary.", row + 1),
                10,
            ));
        }
    }
    Case {
        name: "columns",
        queries: &["Methods", "North 28", "Results", "South 34"],
        pages: vec![lines],
        artwork: Artwork::Latin,
    }
}

pub(super) const PLOTS: [i16; 3] = [580, 365, 150];

fn vector() -> Case {
    let mut lines = vec![line(46, 736, "Oscillations in synthetic time series", 22)];
    for (index, y) in PLOTS.into_iter().enumerate() {
        lines.push(line(
            46,
            y + 108,
            format!("Figure {}. Simulated amplitude", index + 1),
            11,
        ));
    }
    Case {
        name: "vector",
        queries: &["Oscillations", "Figure 2", "Figure 3"],
        pages: vec![lines],
        artwork: Artwork::Plots,
    }
}

pub(super) fn scan() -> Case {
    Case {
        name: "scan",
        queries: &[],
        pages: vec![vec![]],
        artwork: Artwork::Scan,
    }
}

/// Return all six fixtures in generation order.
pub(super) fn all() -> [Case; 6] {
    [
        english(),
        japanese(),
        formula(),
        columns(),
        vector(),
        scan(),
    ]
}
