//! Clipboard output is plain text. Never pass review comments to a renderer.

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Lane {
    Main,
    Branch,
    Detail,
}

pub(super) struct Metric<'a> {
    pub label: &'a str,
    pub item: &'a str,
    pub count: usize,
    pub lane: Lane,
}

fn plain(cell: &str) -> String {
    let text = cell.replace(['\n', '\r', '\t'], " ");
    // Do not let project names or reasons become spreadsheet formulas.
    if text.trim_start().starts_with([
        '=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}',
    ]) {
        format!("'{text}")
    } else {
        text
    }
}

pub(super) fn tsv(header: [&str; 5], project: &str, scope: &str, metrics: &[Metric<'_>]) -> String {
    let mut text = header.join("\t");
    let prefix = format!("\n{}\t{}\t", plain(project), plain(scope));
    for metric in metrics {
        text.push_str(&prefix);
        text.push_str(&plain(metric.label));
        text.push('\t');
        text.push_str(&plain(metric.item));
        text.push('\t');
        text.push_str(&metric.count.to_string());
    }
    text
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// A standalone flow diagram, without project names, per-report text or
// individual reasons. The table retains the detailed reason breakdown.
pub(super) fn diagram(title: &str, metrics: &[Metric<'_>]) -> String {
    let mut content = format!(
        r#"<text x="24" y="30" font-weight="bold">{}</text>"#,
        xml(title)
    );
    let mut y = 54;
    let mut last = None;
    for m in metrics.iter().filter(|m| m.lane != Lane::Detail) {
        let main = m.lane == Lane::Main;
        let x = if main { 24 } else { 440 };
        if let Some(prev) = last {
            let line = if main {
                format!("M224 {} V{y}", prev + 40)
            } else {
                format!("M424 {} H432 V{} H440", prev + 20, y + 20)
            };
            content.push_str(&format!(
                r##"<path d="{line}" fill="none" stroke="#00468b" stroke-width="2"/>"##
            ));
        }
        if main {
            last = Some(y);
        }
        let fill = if main { "#e4edf7" } else { "#ffffff" };
        let label = xml(m.label);
        let count = m.count;
        content.push_str(&format!(r##"<g transform="translate({x} {y})"><rect width="400" height="40" fill="{fill}" stroke="#00468b" rx="6"/><text x="12" y="26">{label}</text><text x="388" y="26" text-anchor="end" font-weight="bold">{count}</text></g>"##));
        y += 56;
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 864 {y}" width="864" height="{y}" fill="#162e48" font-family="sans-serif" font-size="16">{content}</svg>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_keeps_one_row_per_count_and_escapes_formulas() {
        let line = Metric {
            label: "Primary exclusion",
            item: "=2+3\tAfter\nline",
            count: 14,
            lane: Lane::Detail,
        };
        let text = tsv(
            ["Project", "Scope", "Group", "Item", "Count"],
            "@study",
            "Review",
            &[line],
        );
        let rows: Vec<_> = text.lines().collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], "Project\tScope\tGroup\tItem\tCount");
        assert_eq!(
            rows[1],
            "'@study\tReview\tPrimary exclusion\t'=2+3 After line\t14"
        );
    }

    #[test]
    fn svg_only_includes_flow_totals_and_escapes_markup() {
        let lines = [
            Metric {
                label: "Screened & eligible",
                item: "",
                count: 10,
                lane: Lane::Main,
            },
            Metric {
                label: "<excluded>",
                item: "",
                count: 2,
                lane: Lane::Branch,
            },
            Metric {
                label: "Excluded",
                item: "confidential",
                count: 2,
                lane: Lane::Detail,
            },
            Metric {
                label: "Included",
                item: "",
                count: 8,
                lane: Lane::Main,
            },
        ];
        let svg = diagram("A & B", &lines);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("A &amp; B"));
        assert!(svg.contains("Screened &amp; eligible"));
        assert!(svg.contains("&lt;excluded&gt;"));
        assert!(!svg.contains("confidential"));
        assert_eq!(svg.matches("<rect ").count(), 3);
        assert_eq!(svg.matches("<path ").count(), 2);
        assert!(svg.ends_with("</svg>"));
    }
}
