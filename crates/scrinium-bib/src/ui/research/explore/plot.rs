use super::*;
use gpui::{PathBuilder, canvas, fill, point, rgb as fixed};
use reference_domain::relations::Edge;

const WIDTH: f32 = 352.;
const HEIGHT: f32 = WIDTH;
const HALF: f32 = 19.;
type XY = (f32, f32);

fn project(x: f32, y: f32) -> XY {
    (
        WIDTH / 2. + (WIDTH / 2. - 24.) * x,
        HEIGHT / 2. - (HEIGHT / 2. - 24.) * y,
    )
}

fn clear(pos: XY, used: &[XY]) -> bool {
    used.iter()
        .all(|&(x, y)| (pos.0 - x).abs() >= 2. * HALF + 2. || (pos.1 - y).abs() >= 24.)
}

// Keep the true PCA coordinates. Only displace a label, with a leader to its point.
fn label_at(anchor: XY, used: &[XY]) -> XY {
    if clear(anchor, used) {
        return anchor;
    }
    let distance = |(x, y): XY| (x - anchor.0).hypot(y - anchor.1);
    (0..8)
        .flat_map(|col| (0..13).map(move |row| (22. + col as f32 * 42., 15. + row as f32 * 25.)))
        .filter(|&p| clear(p, used))
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(anchor)
}

const PALETTE: [u32; 8] = [
    0x005486, 0xa34822, 0x745399, 0x386280, 0x95365e, 0x885e11, 0x4557a4, 0x933334,
];
fn color(group: Option<usize>) -> u32 {
    group.map_or(0x5d6370, |g| PALETTE[g % PALETTE.len()])
}

struct Line {
    a: XY,
    b: XY,
    arrow: bool,
    color: u32,
}

fn plot(lines: Vec<Line>, dots: Vec<(XY, u32)>) -> Div {
    div()
        .relative()
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .flex_shrink_0()
        .bg(rgb(HOVER))
        .rounded_md()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let at = |(x, y): XY| bounds.origin + point(px(x), px(y));
                    for Line { a, b, arrow, color } in lines {
                        let mut path = PathBuilder::stroke(px(1.5));
                        path.move_to(at(a));
                        path.line_to(at(b));
                        if arrow {
                            let angle = (b.1 - a.1).atan2(b.0 - a.0);
                            let (dy, dx) = angle.sin_cos();
                            let gap = (HALF / dx.abs()).min(11. / dy.abs()) + 2.;
                            let tip = (b.0 - gap * dx, b.1 - gap * dy);
                            for side in [-4., 4.] {
                                path.move_to(at(tip));
                                path.line_to(at((
                                    tip.0 - 8. * dx + side * dy,
                                    tip.1 - 8. * dy - side * dx,
                                )));
                            }
                        }
                        if let Ok(shape) = path.build() {
                            window.paint_path(shape, rgb(color));
                        }
                    }
                    for ((x, y), color) in dots {
                        let mut dot = fill(
                            Bounds::new(at((x - 3., y - 3.)), size(px(6.), px(6.))),
                            fixed(color),
                        );
                        dot.corner_radii = px(3.).into();
                        window.paint_quad(dot);
                    }
                },
            )
            .size_full(),
        )
}

fn marker(i: usize, (x, y): XY, color: u32, selected: bool) -> Div {
    div()
        .absolute()
        .left(px(x - HALF))
        .top(px(y - 11.))
        .w(px(HALF * 2.))
        .h(px(22.))
        .rounded_md()
        .bg(fixed(color))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(11.))
        .text_color(fixed(0xffffff))
        .when(selected, |s| s.border_2().border_color(rgb(INK)))
        .child((i + 1).to_string())
}

impl Desk {
    pub(super) fn map(&self, points: &[Point], cx: &Context<Self>) -> Div {
        let (nav, range) = self.list_page(points.len(), 16, cx);
        let dots = points
            .iter()
            .map(|p| (project(p.x, p.y), color(p.group)))
            .collect::<Vec<_>>();
        let mut lines = vec![
            Line {
                a: project(-1., 0.),
                b: project(1., 0.),
                arrow: false,
                color: LINE,
            },
            Line {
                a: project(0., -1.),
                b: project(0., 1.),
                arrow: false,
                color: LINE,
            },
        ];
        let mut labels = Vec::new();
        for i in range.clone() {
            let a = dots[i].0;
            let b = label_at(a, &labels);
            if a != b {
                lines.push(Line {
                    a,
                    b,
                    arrow: false,
                    color: MUTED,
                });
            }
            labels.push(b);
        }
        let mut figure = plot(lines, dots);
        let focus = self.atlas.focus;
        for (i, pos) in range.clone().zip(labels) {
            figure = figure.child(
                marker(i, pos, color(points[i].group), focus == Some(i))
                    .id(("atlas-dot", i))
                    .hover(|s| s.border_1().border_color(rgb(INK)))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.atlas.focus = Some(i);
                        cx.notify();
                    })),
            );
        }
        let mut panel = v_flex()
            .w_full()
            .gap_2()
            .child(muted(t("atlas-pca")))
            .child(nav)
            .child(figure);
        if let Some(i) = focus.filter(|i| range.contains(i)) {
            let p = &points[i];
            panel = panel.child(div().text_color(rgb(ACCENT)).child(format!(
                "#{}  ({:.2}, {:.2})  {}",
                i + 1,
                p.x,
                p.y,
                self.rows[i].title
            )));
        }
        for i in range {
            let group = points[i]
                .group
                .map_or_else(|| "-".to_owned(), |g| (g + 1).to_string());
            panel = panel.child(
                self.paper_line(i, format!("#{}  [{group}]", i + 1), cx)
                    .when(focus == Some(i), |s| s.bg(rgb(TINT))),
            );
        }
        panel
    }

    pub(super) fn graph_plot(&self, edges: &[&Edge], cx: &Context<Self>) -> Div {
        let ids = &self.atlas.positions;
        let nodes = edges
            .iter()
            .flat_map(|e| [ids[&e.from], ids[&e.to]])
            .collect::<BTreeSet<_>>();
        let mut positions = HashMap::new();
        for (n, &i) in nodes.iter().enumerate() {
            let angle = std::f32::consts::TAU * n as f32 / nodes.len() as f32;
            positions.insert(i, project(angle.cos(), angle.sin()));
        }
        let lines = edges
            .iter()
            .map(|e| Line {
                a: positions[&ids[&e.from]],
                b: positions[&ids[&e.to]],
                arrow: e.kind != Relation::SharedAuthor,
                color: match e.kind {
                    Relation::Citation => ACCENT,
                    Relation::SharedAuthor => MUTED,
                    Relation::ProjectLink => 0x9761bd,
                },
            })
            .collect();
        let mut figure = plot(lines, Vec::new());
        for i in nodes {
            figure = figure.child(
                marker(i, positions[&i], PALETTE[0], false)
                    .id(("atlas-node", i))
                    .hover(|s| s.border_1().border_color(rgb(INK)))
                    .on_click(cx.listener(move |d, _, w, cx| {
                        if let Some(row) = d.rows.get(i) {
                            d.review(row.clone(), w, cx);
                        }
                    })),
            );
        }
        figure
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_preserves_axes_and_keeps_extremes_visible() {
        let a = project(-1., -1.);
        let b = project(1., 1.);
        assert!(a.0 >= HALF && a.1 <= HEIGHT - 12.);
        assert!(b.0 <= WIDTH - HALF && b.1 >= 12.);
        assert!(a.0 < b.0 && a.1 > b.1);
        assert_eq!(project(0., 0.), (WIDTH / 2., HEIGHT / 2.));
    }

    #[test]
    fn equal_distances_on_the_two_axes_occupy_equal_space() {
        let center = project(0., 0.);
        assert_eq!(project(1., 0.).0 - center.0, center.1 - project(0., 1.).1);
    }

    #[test]
    fn coincident_points_still_have_distinct_click_targets() {
        for anchor in [project(-1., 1.), project(0., 0.)] {
            let mut used = Vec::new();
            for _ in 0..16 {
                let pos = label_at(anchor, &used);
                assert!(clear(pos, &used));
                assert!((HALF..=WIDTH - HALF).contains(&pos.0));
                assert!((12.0..=HEIGHT - 12.).contains(&pos.1));
                used.push(pos);
            }
            assert_eq!(used[0], anchor);
        }
    }
}
