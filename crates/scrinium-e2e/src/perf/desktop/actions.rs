//! Conditions sampled from the private XWD display. Every completed wait also samples ownership.
use serde_json::Value;
#[derive(PartialEq, Debug)]
pub(super) enum Edit {
    Authors,
    Import,
}

pub(super) fn edits(case: &str) -> Result<&'static [Edit]> {
    match case {
        "M02" => Ok(&[Edit::Authors, Edit::Import]),
        "M02-editor" => Ok(&[Edit::Authors]),
        "M02-import" => Ok(&[Edit::Import]),
        _ => Err("Unknown edit diagnostic".into()),
    }
}

pub(super) fn sample(session: &Mutex<Session>) -> Result<Value> {
    session.lock().map_err(|_| "session lock")?.sample()
}

use crate::{
    driver::Desktop,
    environment::Result,
    perf::{framebuffer::Frame, session::Session},
};
use std::sync::Mutex;

pub(super) struct Screen<'a> {
    d: &'a Desktop,
    frame: Frame,
    main: String,
    toolbar: Vec<u8>,
    monitor: Option<&'a Mutex<Session>>,
    key: &'a str,
}

impl<'a> Screen<'a> {
    pub(super) fn attach(
        d: &'a Desktop,
        key: &'a str,
        monitor: Option<&'a Mutex<Session>>,
    ) -> Result<Self> {
        Ok(Self {
            d,
            frame: Frame::monocle(d)?,
            main: d.window()?,
            toolbar: Vec::new(),
            monitor,
            key,
        })
    }

    pub(super) fn wait(&self, label: &str, condition: impl FnMut() -> Result<bool>) -> Result {
        self.d.wait(label, condition)?;
        if let Some(monitor) = self.monitor {
            sample(monitor)?;
        }
        Ok(())
    }

    fn pixels(&self, x: usize, y: usize, w: usize, h: usize) -> Result<Vec<u8>> {
        self.frame.pixels(x, y, w, h)
    }

    fn ink(&self, x: usize, y: usize, w: usize, h: usize) -> Result<bool> {
        let mut seen = [false; 256];
        let mut count = 0;
        for c in self.pixels(x, y, w, h)? {
            if !seen[usize::from(c)] {
                seen[usize::from(c)] = true;
                count += 1;
                if count > 16 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn pinned(&self) -> Result<bool> {
        Ok(self
            .pixels(90, 96, 38, 1)?
            .iter()
            .step_by(3)
            .all(|v| *v < 16))
    }

    fn modal(&self) -> Result<bool> {
        Ok(self.pixels(414, 282, 3, 3)?.iter().any(|v| *v < 20))
    }

    pub(super) fn ready(&mut self) -> Result {
        self.toolbar = self.pixels(10, 6, 3, 3)?;
        self.wait("ready", || self.home())
    }

    pub(super) fn home(&self) -> Result<bool> {
        Ok(self.d.window()? == self.main
            && !self.pinned()?
            && !self.modal()?
            && self.pixels(10, 6, 3, 3)? == self.toolbar)
    }

    pub(super) fn first_row(&self) -> Result {
        self.wait("first row", || self.ink(518, 254, 104, 20))
    }

    pub(super) fn settings(&self, pin: bool) -> Result {
        self.d.open_settings()?;
        self.wait("settings", || self.modal())?;
        if pin {
            self.d.click(597, 665)?;
            self.wait("settings tab", || self.pinned())?;
        }
        self.d.key(&["Escape"])?;
        self.wait("settings closed", || self.home())
    }

    pub(super) fn research(&self) -> Result {
        let d = self.d;
        let split = || -> Result<bool> {
            let line = self.pixels(799, 64, 2, 802)?;
            let first = &line[..3];
            Ok(matches!(first, [220, 227, 232] | [0, 70, 139])
                && line.as_chunks::<3>().0.iter().all(|p| p == first))
        };
        d.click(118, 405)?;
        self.wait("research window", || Ok(d.window()? != self.main))?;
        self.wait("loaded project menu", || {
            Ok(self.pixels(72, 58, 48, 12)?.iter().any(|v| *v < 100))
        })?;
        d.click(100, 28)?;
        self.wait("folded project menu", || {
            Ok(self.pixels(72, 58, 48, 12)?.iter().all(|v| *v > 170))
        })?;
        d.click(1544, 875)?;
        self.wait("research tab", || {
            Ok(d.window()? == self.main && self.pinned()?)
        })?;
        d.click(1405, 81)?;
        self.wait("split", split)?;
        d.click(1501, 81)?;
        self.wait("joined", || Ok(!split()? && self.pinned()?))?;
        d.click(100, 126)?;
        self.wait("retained fold", || {
            Ok(self.pixels(72, 156, 48, 12)?.iter().any(|v| *v < 100))
        })?;
        d.key(&["Escape"])?;
        self.wait("research closed", || self.home())
    }

    pub(super) fn pdf(&self) -> Result {
        let d = self.d;
        d.right_click(518, 264)?;
        self.wait("PDF item", || self.ink(529, 454, 80, 18))?;
        d.click(560, 464)?;
        self.wait("PDF opened", || Ok(d.window()? != self.main))?;
        self.wait("PDF loaded", || {
            Ok(self.ink(336, 65, 90, 18)? && self.ink(114, 17, 34, 18)?)
        })?;
        self.wait("rendered page", || self.ink(380, 294, 221, 44))?;
        d.click(86, 23)?;
        d.key(&["ctrl+a", "1", "Return"])?;
        self.wait("first page", || {
            Ok(self.ink(380, 294, 221, 44)?
                && self.pixels(332, 312, 1, 1)?[1] > 235
                && self.pixels(169, 349, 1, 1)?[0] < 244)
        })?;
        d.click(895, 24)?;
        self.wait("zoom", || self.ink(276, 345, 202, 56))?;
        let previous = self.pixels(52, 16, 16, 18)?;
        d.click(167, 24)?;
        self.wait("second page", || {
            Ok(self.pixels(52, 16, 16, 18)? != previous && self.ink(276, 345, 202, 56)?)
        })?;
        d.click(115, 75)?;
        d.type_text("120")?;
        d.key(&["Return"])?;
        self.wait("fifth page and match", || {
            Ok(self.pixels(80, 357, 1, 1)? == [255, 0, 255] && self.ink(346, 347, 78, 45)?)
        })?;
        d.copy("pending")?;
        d.click(1406, 167)?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        self.wait("selectable text", || {
            Ok(d.clipboard()?
                .replace('\n', " ")
                .contains("Enrolled 120 participants today."))
        })?;
        d.click(72, 23)?;
        d.key(&["ctrl+a", "1", "Return"])?;
        self.wait("reset page", || {
            Ok(self.pixels(80, 357, 1, 1)?[1] > 230 && self.ink(155, 342, 197, 59)?)
        })?;
        d.key(&["Escape"])?;
        self.wait("reader closed", || self.home())
    }

    pub(super) fn search(&self) -> Result {
        let d = self.d;
        for (text, expected) in [("nomatchfixture", false), ("Ordinary", true)] {
            d.key(&["ctrl+f", "ctrl+a"])?;
            d.type_text(text)?;
            d.key(&["Return"])?;
            self.wait(text, || Ok(self.ink(518, 254, 104, 20)? == expected))?;
        }
        d.copy("pending")?;
        self.wait("selected search hit", || {
            d.key(&["ctrl+f", "Down", "ctrl+c"])?;
            Ok(d.clipboard()? == self.key)
        })
    }

    pub(super) fn edit(&self, case: &str) -> Result {
        for action in edits(case)? {
            match action {
                Edit::Authors => self.authors()?,
                Edit::Import => self.import()?,
            }
        }
        Ok(())
    }

    fn authors(&self) -> Result {
        let d = self.d;
        d.right_click(518, 264)?;
        self.wait("edit item", || self.ink(529, 302, 52, 18))?;
        d.click(550, 306)?;
        self.wait("editor", || self.ink(1230, 782, 154, 20))?;
        self.wait("author", || Ok(self.pixels(1240, 630, 1, 1)?[0] < 45))?;
        d.click(1390, 578)?;
        self.wait("collapsed authors", || {
            Ok(self.pixels(1240, 630, 1, 1)?[0] > 180)
        })?;
        d.click(1390, 578)?;
        self.wait("expanded authors", || {
            Ok(self.pixels(1240, 630, 1, 1)?[0] < 45)
        })?;
        d.click(1536, 794)?;
        self.wait("returned to detail", || self.ink(1230, 280, 154, 22))
    }

    fn import(&self) -> Result {
        let d = self.d;
        d.click(342, 29)?;
        self.wait("import", || {
            Ok(d.window()? != self.main && self.ink(27, 346, 94, 20)?)
        })?;
        d.click(273, 148)?;
        d.copy(
            d.home()
                .join("trial.nbib")
                .to_str()
                .ok_or("invalid import path")?,
        )?;
        d.key(&["ctrl+v"])?;
        d.click(66, 356)?;
        self.wait("one preview row and detail", || {
            Ok(self.ink(130, 185, 205, 22)?
                && self.ink(809, 300, 63, 22)?
                && self.pixels(1400, 816, 1, 1)?[0] < 45)
        })?;
        d.click(1537, 824)?;
        self.wait("import closed", || self.home())
    }
}
