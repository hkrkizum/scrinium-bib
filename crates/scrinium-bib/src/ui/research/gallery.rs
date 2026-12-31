//! Gallery is a projection of the current page, never an independent selection.
//! Decode one page at a time in the isolated PDF worker, after metadata arrives.
mod catalog;

use super::*;
use crate::ui::viewer;
use gpui::{RenderImage, img};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Gallery {
    cards: BTreeMap<ReferenceId, Card>,
    queue: VecDeque<Job>,
    generation: u64,
    rendering: bool,
    stale: bool,
    initialized: bool,
}

struct Job {
    work: ReferenceId,
    attachment: i64,
    page: usize,
}

struct Card {
    paper: catalog::Card,
    cover: Cover,
}

enum Cover {
    Status(&'static str),
    Ready {
        place: Box<Place>,
        page: usize,
        count: usize,
        image: Arc<RenderImage>,
    },
}

impl Cover {
    fn discard(self, cx: &mut App) {
        if let Self::Ready { image, .. } = self {
            cx.drop_image(image, None);
        }
    }
}

impl Gallery {
    fn clear(&mut self, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.queue.clear();
        self.stale = false;
        for card in std::mem::take(&mut self.cards).into_values() {
            card.cover.discard(cx);
        }
        // Keep the busy slot reserved until the previous worker returns.
    }

    fn fill(&mut self, papers: Vec<catalog::Card>) {
        for paper in papers {
            let work = paper.work;
            let state = match &paper.file {
                None => "gallery-none",
                Some(a) if a.missing => "gallery-missing",
                Some(a) => {
                    self.queue.push_back(Job {
                        work,
                        attachment: a.id,
                        page: 1,
                    });
                    "gallery-loading"
                }
            };
            self.cards.insert(
                work,
                Card {
                    paper,
                    cover: Cover::Status(state),
                },
            );
        }
    }
}

fn decode(path: &Path, job: &Job) -> Option<Cover> {
    let db = SqliteStore::open_existing(path).ok()?;
    let source = db.pdf_source(job.attachment).ok()?;
    if source.attachment.work_id != job.work {
        return None;
    }
    let bytes = db.pdf_bytes(&source).ok()?;
    drop(db);
    let (data, count) = viewer::thumbnail(&bytes, job.page).ok()?;
    Some(Cover::Ready {
        place: Box::new(Place::thumbnail(
            job.work,
            job.attachment,
            source.sha256?,
            job.page,
        )),
        page: job.page,
        count,
        image: Arc::new(RenderImage::new([image::Frame::new(data)])),
    })
}

impl Desk {
    pub(super) fn load_gallery(&mut self, cx: &mut Context<Self>) {
        self.gallery.clear(cx);
        if self.presentation() != ViewKind::Gallery || self.rows.is_empty() {
            return;
        }
        if !self.gallery.initialized {
            self.gallery.initialized = true;
            cx.on_release(|desk, cx| desk.gallery.clear(cx)).detach();
        }
        let path = self.path.clone();
        let generation = self.gallery.generation;
        let slice: Vec<_> = self
            .rows
            .iter()
            .skip(self.page * grid::PAGE)
            .take(grid::PAGE)
            .map(|row| (row.work, row.latest.report))
            .collect();
        let task = cx.background_spawn(async move { catalog::load(&path, &slice) });
        cx.spawn(async move |view, cx| {
            let papers = task.await;
            // The window may close while the file system is being read.
            let _ = view.update(cx, |desk, cx| {
                if generation != desk.gallery.generation {
                    return;
                }
                if let Some(papers) = papers
                    && desk.chosen_ids(cx).is_some()
                {
                    desk.gallery.fill(papers);
                    desk.render_next_thumbnail(cx);
                } else {
                    desk.gallery.stale = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_next_thumbnail(&mut self, cx: &mut Context<Self>) {
        if self.gallery.rendering {
            return;
        }
        let Some(job) = self.gallery.queue.pop_front() else {
            return;
        };
        self.gallery.rendering = true;
        let path = self.path.clone();
        let generation = self.gallery.generation;
        let work = job.work;
        let task = cx.background_spawn(async move { decode(&path, &job) });
        cx.spawn(async move |view, cx| {
            let cover = task.await.unwrap_or(Cover::Status("gallery-damaged"));
            // Dropping a gallery cancels queued jobs, not the one in flight.
            let _ = view.update(cx, |desk, cx| {
                desk.gallery.rendering = false;
                if desk.chosen_ids(cx).is_none() {
                    desk.gallery.clear(cx);
                    desk.gallery.stale = true;
                } else if generation == desk.gallery.generation
                    && let Some(card) = desk.gallery.cards.get_mut(&work)
                {
                    card.cover = cover;
                }
                desk.render_next_thumbnail(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn turn_thumbnail(&mut self, work: ReferenceId, next: bool, cx: &mut Context<Self>) {
        let Some(card) = self.gallery.cards.get_mut(&work) else {
            return;
        };
        let Cover::Ready {
            page, count, place, ..
        } = &card.cover
        else {
            return;
        };
        let Some(attachment) = place.attachment else {
            return;
        };
        let page = if next {
            page + 1
        } else {
            page.saturating_sub(1)
        };
        if !(1..=*count).contains(&page) {
            return;
        }
        std::mem::replace(&mut card.cover, Cover::Status("gallery-loading")).discard(cx);
        self.gallery.queue.push_front(Job {
            work,
            attachment,
            page,
        });
        self.render_next_thumbnail(cx);
        cx.notify();
    }

    pub(super) fn gallery_cards(
        &self,
        book: &Book,
        rows: &[ResearchRow],
        spec: &ViewSpec,
        cx: &Context<Self>,
    ) -> Div {
        let mut cards = h_flex().w_full().flex_wrap().gap_3().items_start();
        let columns: Vec<_> = spec
            .columns
            .iter()
            .map(|&(col, _)| col)
            .filter(|&col| book.shown(col))
            .collect();
        for (i, row) in rows.iter().enumerate() {
            let card = self.gallery.cards.get(&row.work);
            let mut block = v_flex()
                .w(px(272.))
                .flex_shrink_0()
                .p_2()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(0xffffff))
                .child(preview(card, self.gallery.stale, i, cx));
            for (j, &col) in columns.iter().enumerate() {
                match col {
                    Column::Title => {
                        let item = row.clone();
                        block = block.child(
                            div()
                                .id(("gallery-paper", i))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(ACCENT)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_clamp(3)
                                .child(row.title.clone())
                                .on_click(
                                    cx.listener(move |d, _, w, cx| d.review(item.clone(), w, cx)),
                                ),
                        );
                        if let Some(card) = card {
                            if !card.paper.byline.is_empty() {
                                block = block.child(muted(card.paper.byline.clone()).line_clamp(2));
                            }
                            if !card.paper.excerpt.is_empty() {
                                block = block.child(
                                    div()
                                        .text_sm()
                                        .line_clamp(4)
                                        .child(card.paper.excerpt.clone()),
                                );
                            }
                        }
                    }
                    Column::Year => {
                        if let Some(year) = row.year {
                            block = block.child(muted(year.to_string()));
                        }
                    }
                    _ => {
                        if let Column::Field(id) = col {
                            if !book.cells.contains_key(&(row.latest.report, id)) {
                                continue;
                            }
                            block = block.child(muted(book.label(col)).truncate());
                        }
                        block = block.child(book.datum(i * columns.len() + j, row, col, 254, cx));
                    }
                }
            }
            cards = cards.child(block);
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(muted(t(if self.gallery.stale {
                "stale"
            } else {
                "gallery-hint"
            })))
            .child(cards)
    }
}

fn preview(card: Option<&Card>, stale: bool, index: usize, cx: &Context<Desk>) -> Div {
    let panel = v_flex()
        .w_full()
        .items_center()
        .justify_center()
        .h(px(196.))
        .gap_1()
        .rounded_md()
        .bg(rgb(HOVER));
    let Some(card) = card else {
        return panel.child(muted(t(if stale {
            "gallery-damaged"
        } else {
            "gallery-loading"
        })));
    };
    let work = card.paper.work;
    match &card.cover {
        Cover::Status(message) => {
            let panel = panel.child(muted(t(message)));
            if let Some(file) = &card.paper.file
                && !file.missing
                && *message == "gallery-damaged"
            {
                let id = file.id;
                return panel.child(button(
                    ("gallery-retry", index),
                    t("gallery-open"),
                    cx,
                    move |d, w, cx| d.open_page(Place::file(work, id), w, cx),
                ));
            }
            panel
        }
        Cover::Ready {
            place,
            page,
            count,
            image,
        } => {
            let size = image.size(0);
            let width = size.width.0 as f32;
            let height = size.height.0 as f32;
            let scale = (250. / width).min(160. / height);
            let place = place.as_ref().clone();
            let open = place.clone();
            panel
                .child(
                    div()
                        .id(("gallery-preview", index))
                        .w(px(width * scale))
                        .h(px(height * scale))
                        .cursor_pointer()
                        .child(img(image.clone()).size_full())
                        .on_click(cx.listener(move |d, _, w, cx| d.open_page(open.clone(), w, cx))),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            button(("gallery-prev", index), "<", cx, move |d, _, cx| {
                                d.turn_thumbnail(work, false, cx)
                            })
                            .disabled(*page <= 1),
                        )
                        .child(muted(format!("{page} / {count}")))
                        .child(
                            button(("gallery-next", index), ">", cx, move |d, _, cx| {
                                d.turn_thumbnail(work, true, cx)
                            })
                            .disabled(page >= count),
                        )
                        .child(button(
                            ("gallery-open", index),
                            t("gallery-open"),
                            cx,
                            move |d, w, cx| d.open_page(place.clone(), w, cx),
                        )),
                )
        }
    }
}
