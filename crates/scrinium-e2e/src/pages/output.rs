//! Style previews and draft protection in the independent output window.
use crate::{driver::Desktop, environment::Result};
use std::fs;

pub(super) fn preview(d: &Desktop) -> Result<bool> {
    d.dark(1351, 827, 8, 10, 40)
}
pub(super) fn manager(d: &Desktop, main: &str) -> Result {
    d.wait("output style window", || {
        Ok(d.window()? != main && d.dark(94, 828, 54, 13, 80)?)
    })?;
    d.wait("formatted preview", || preview(d))
}

fn cancel(d: &Desktop) -> Result {
    let verify = || -> Result {
        d.copy("pending")?;
        d.click(86, 218)?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        d.copied("style prefix", "draftprefix")
    };
    let prefix = || d.pixels(24, 210, 133, 16);
    let discard = || -> Result<bool> {
        Ok(d.pixels(840, 468, 75, 50)?
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0].saturating_sub(p[2]) > 150))
    };
    d.click(1415, 26)?;
    d.wait("style editor", || {
        Ok(d.pixels(26, 779, 4, 4)?.iter().all(|b| *b < 155))
    })?;
    d.click(86, 218)?;
    d.key(&["ctrl+a"])?;
    d.type_text("draftprefix")?;
    verify()?;
    d.key(&["Home"])?;
    d.wait("unselected prefix", || {
        Ok(prefix()?.iter().step_by(3).filter(|b| **b == 255).count() > 1700)
    })?;
    let original = prefix()?;
    d.key(&["Escape"])?;
    d.wait("discard prompt", discard)?;
    d.key(&["Escape"])?;
    d.wait("prompt dismissed", || Ok(!discard()?))?;
    d.wait("retained draft", || Ok(original == prefix()?))?;
    verify()?;
    d.key(&["Escape"])?;
    d.wait("second prompt", discard)?;
    d.click(869, 490)?;
    d.wait("editor closed", || preview(d))
}
fn sidebar(d: &Desktop) -> Result {
    let content = |y| d.dark(12, y, 300, 45, 216);
    d.click(80, 111)?;
    d.type_text("absentstyle")?;
    d.wait("no matching style", || Ok(content(235)? && !content(305)?))?;
    d.click(45, 212)?;
    d.wait("fold styles", || Ok(!content(235)?))?;
    d.click(45, 74)?;
    d.wait("fold filters", || Ok(!content(145)?))?;
    d.click(45, 116)?;
    d.wait("results shift up", || content(145))?;
    d.click(45, 74)?;
    d.wait("restore filters", || content(235))?;
    d.copy("waiting")?;
    d.click(80, 111)?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("saved query", "absentstyle")?;
    d.click(302, 74)?;
    d.wait("catalog reset", || Ok(content(305)? && preview(d)?))
}
pub(crate) fn output(d: &Desktop) -> Result {
    d.start(Some(&d.db), |d| {
        let copy = |y, expected: &str| {
            d.wait(&format!("formatted copy: {expected}"), || {
                if !d.dark(1510, y - 5, 65, 10, 100)? {
                    return Ok(false);
                }
                d.copy("pending")?;
                d.click(1532, y)?;
                Ok(d.clipboard()? == expected)
            })
        };
        d.ink("first title", 500, 255, 42, 17)?;
        d.click(540, 265)?;
        d.wait("saved preview", || {
            Ok(d.dark(1230, 118, 52, 3, 100)? && d.dark(1222, 287, 46, 12, 50)?)
        })?;
        d.click(1376, 127)?;
        d.ink("output tab", 1374, 118, 8, 3)?;
        copy(295, "(1)")?;
        copy(393, "1. alpine.")?;
        d.click(1380, 216)?;
        d.ink("APA option", 1200, 272, 102, 11)?;
        d.click(1265, 277)?;
        copy(295, "(Alpine, n.d.)")?;
        for y in [297, 265, 297] {
            d.click(540, y)?;
        }
        copy(393, "boreal. (n.d.).")?;
        d.right_click(540, 265)?;
        d.ink("row menu", 554, 277, 54, 12)?;
        d.click(586, 282)?;
        d.ink("metadata tab", 1230, 118, 52, 3)?;
        d.right_click(540, 297)?;
        d.ink("output item", 554, 365, 82, 12)?;
        d.click(610, 370)?;
        copy(393, "boreal. (n.d.).")?;
        let main = d.window()?;
        d.open_style_manager()?;
        manager(d, &main)?;
        sidebar(d)?;
        cancel(d)?;
        d.click(55, 832)?;
        d.ink("manage styles", 49, 769, 65, 11)?;
        d.click(98, 774)?;
        d.ink("duplicate", 1460, 70, 10, 12)?;
        d.click(525, 76)?;
        d.type_text("My house format")?;
        d.click(1475, 76)?;
        let catalog = d.config.with_file_name("styles/catalog.json");
        d.wait("new style saved", || {
            Ok(catalog.is_file()
                && fs::read_to_string(&catalog)?.contains("My house format")
                && preview(d)?)
        })?;
        d.key(&["alt+j"])?;
        d.wait("library", || Ok(d.window()? == main))?;
        copy(295, "(Boreal, n.d.)")?;
        d.click(1378, 216)?;
        d.ink("new style", 1160, 476, 38, 12)?;
        d.click(1200, 482)?;
        copy(295, "(1)")?;
        d.key(&["alt+j"])?;
        d.wait("same manager", || Ok(d.window()? != main))?;
        d.key(&["Escape"])?;
        d.wait("closed manager", || Ok(d.window()? == main))?;
        d.click(1260, 127)?;
        d.ink("metadata", 1230, 118, 52, 3)
    })
}
