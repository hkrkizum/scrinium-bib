//! Only the active snapshot owns a worker. Fetch at most one page at a time.
use super::{Pages, Panel, Raster, budget, flow, label};
use crate::services::word_pages::{Atlas, Book};
use gpui::{App, AppContext, Context, Window};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(super) struct Proof {
    pub(super) book: Option<Arc<Book>>,
    pub(super) map: Arc<Atlas>,
    pub(super) aligned: Vec<Option<usize>>,
    pub(super) sizes: Vec<[f32; 2]>,
    pub(super) strip: flow::Strip,
    pub(super) cache: HashMap<usize, (bool, u16, Raster)>,
    pub(super) failed: HashSet<usize>,
    pub(super) fetching: bool,
}

impl Proof {
    pub(super) fn release(self, cx: &mut App) {
        if let Some(book) = self.book {
            cx.background_spawn(async move {
                drop(book);
            })
            .detach();
        }
        for (_, _, page) in self.cache.into_values() {
            page.release(None, cx);
        }
    }
}

impl Pages {
    pub(in crate::ui::word_panel) fn tick(&mut self, window: &mut Window, cx: &mut Context<Panel>) {
        if self.opening {
            return;
        }
        let Some(ticket) = self.ticket.as_ref().map(|r| r.0.clone()) else {
            return;
        };
        let y = self.offset();
        let Some(proof) = self.proof.as_mut() else {
            return;
        };
        let strip = &proof.strip;
        let visible = strip.visible(y, self.viewport[1]);
        self.index = strip.preferred(y, self.viewport[1], self.pin);
        if self.pin.is_some_and(|(n, _)| n != self.index) {
            self.pin = None;
        }
        let order = flow::priorities(self.index, visible.clone(), proof.sizes.len());
        let sharp =
            strip.cells[self.index].width * self.device_scale > proof.sizes[self.index][0] * 1.125;
        let keep = budget::plan(&proof.sizes, &order, visible, sharp);
        for (_, (_, _, old)) in proof
            .cache
            .extract_if(|n, _| !keep.iter().any(|(id, _, _)| id == n))
        {
            old.release(Some(window), cx);
        }
        if proof.fetching {
            return;
        }
        let Some((n, compact, cap)) = keep.into_iter().find(|&(n, compact, cap)| {
            !proof.failed.contains(&n)
                && proof
                    .cache
                    .get(&n)
                    .is_none_or(|(low, edge, _)| compact != *low || cap != *edge)
        }) else {
            return;
        };
        let Some(book) = proof.book.clone() else {
            return;
        };
        proof.fetching = true;
        let cancel = ticket.clone();
        let work = cx.background_spawn(async move {
            let page = book
                .sized(n, &cancel, compact, cap)
                .map_err(|_| label("page-error"))?;
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(label("page-error"));
            }
            Raster::decode(page)
        });
        cx.spawn_in(window, async move |view, cx| {
            let answer = work.await;
            // Closing the window also releases the active proof.
            let _ = view.update_in(cx, |panel, window, cx| {
                if !panel.pages.is_current(&ticket) {
                    return;
                }
                let Some(proof) = panel.pages.proof.as_mut() else {
                    return;
                };
                proof.fetching = false;
                match answer {
                    Ok(page) => {
                        if let Some((_, _, old)) = proof.cache.insert(n, (compact, cap, page)) {
                            old.release(Some(window), cx);
                        }
                    }
                    Err(_) => {
                        proof.failed.insert(n);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
