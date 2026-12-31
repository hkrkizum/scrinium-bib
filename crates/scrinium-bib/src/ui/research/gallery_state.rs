//! Thumbnail lifecycle, independent of the active layout.
use super::*;
use crate::services::research::catalog;
use gpui::RenderImage;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Gallery {
    pub(super) cards: BTreeMap<ReferenceId, Card>,
    pub(super) queue: VecDeque<Job>,
    pub(super) generation: u64,
    pub(super) rendering: bool,
    pub(super) stale: bool,
    pub(super) initialized: bool,
}

pub(super) struct Job {
    pub(super) work: ReferenceId,
    pub(super) attachment: i64,
    pub(super) page: usize,
}

pub(super) struct Card {
    pub(super) paper: catalog::Card,
    pub(super) cover: Cover,
}

pub(super) enum Cover {
    Status(&'static str),
    Ready {
        place: Box<Place>,
        page: usize,
        count: usize,
        image: Arc<RenderImage>,
    },
}

impl Cover {
    pub(super) fn discard(self, cx: &mut App) {
        if let Self::Ready { image, .. } = self {
            cx.drop_image(image, None);
        }
    }
}

impl Gallery {
    pub(super) fn clear(&mut self, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.queue.clear();
        self.stale = false;
        for card in std::mem::take(&mut self.cards).into_values() {
            card.cover.discard(cx);
        }
        // Keep the busy slot reserved until the previous worker returns.
    }

    pub(super) fn fill(&mut self, papers: Vec<catalog::Card>) {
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
