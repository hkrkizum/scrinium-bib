//! Interactions with the rendered paper and compact side-by-side window.
use crate::{driver::Desktop, environment::Result};
pub(super) fn copy_contains(d: &Desktop, label: &str, x: i32, y: i32, text: &str) -> Result {
    d.copy("no selection")?;
    d.wait(label, || {
        if d.clipboard()?.contains(text) {
            return Ok(true);
        }
        d.click(x, y)?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        Ok(false)
    })
}

pub(super) fn expect_text(d: &Desktop, what: &str, text: &str) -> Result {
    copy_contains(d, what, 920, 186, text)
}

pub(super) fn paper_selection(rgb: &[u8]) -> bool {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .filter(|p| p[2].saturating_sub(p[0]) > 15)
        .count()
        > 20
}

pub(super) fn diagnostic(rgb: &[u8]) -> bool {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .filter(|p| p[0] > 235 && (161..216).contains(&p[1]) && p[1].abs_diff(p[2]) < 12)
        .count()
        > 120
}

pub(super) fn links(d: &Desktop) -> Result {
    let selected = |x| -> Result<bool> { Ok(paper_selection(&d.pixels(x, 310, 24, 30)?)) };
    d.wait("formatted first citation", || selected(274))?;
    d.copy("no selection")?;
    d.wait("selection through the last word", || {
        if selected(336)? {
            return Ok(true);
        }
        d.drag(199, 363, 325)?;
        Ok(false)
    })?;
    d.key(&["ctrl+c"])?;
    d.wait("selected formatted text", || {
        Ok(d.clipboard()?.contains("First (1) end"))
    })?;
    d.click(285, 325)?;
    d.wait("page citation details", || d.varied(1307, 113, 165, 21))?;
    d.key(&["Escape"])?;
    d.wait("full page restored", || Ok(!d.varied(1307, 113, 165, 21)?))?;
    d.key(&["ctrl+f"])?;
    d.copy("@Alpha")?;
    d.key(&["ctrl+v", "Return"])?;
    let marked = |x, y| -> Result<bool> {
        Ok(d.pixels(x, y, 28, 39)?
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p[0] > 236 && p[1] > 188 && p[2] < 195)
            .count()
            > 10)
    };
    d.wait("page key search", || marked(273, 360))?;
    d.key(&["Return"])?;
    d.wait("second occurrence on paper", || marked(310, 490))?;
    d.key(&["Escape"])?;
    d.wait("paper after search", || d.varied(185, 303, 214, 35))
}

fn float(d: &Desktop, width: &str) -> Result<String> {
    let window = d.window()?;
    d.xdo(&["mousemove", "--window", &window, "140", "200"])?;
    d.key(&["alt+shift+space"])?;
    d.xdo(&["windowsize", &window, width, "730"])?;
    d.xdo(&["windowmove", &window, "50", "60"])?;
    Ok(window)
}

fn maximize(d: &Desktop, preview: &str) -> Result {
    d.key(&["alt+shift+space"])?;
    d.wait("preview maximized", || {
        Ok(d.xdo(&["getwindowgeometry", "--shell", preview])?
            .lines()
            .any(|l| l == "WIDTH=1600"))
    })
}

pub(super) fn resize(d: &Desktop) -> Result {
    let preview = float(d, "540")?;
    d.wait("fit manuscript width", || d.varied(71, 110, 154, 20))?;
    d.key(&["ctrl+equal"])?;
    d.wait("zoomed paper", || Ok(!d.varied(82, 107, 120, 12)?))?;
    d.xdo(&["keydown", "Control_L", "click", "4", "keyup", "Control_L"])?;
    d.wait("wheel zoom", || d.varied(25, 132, 43, 9))?;
    d.key(&["ctrl+0"])?;
    d.wait("actual size and line start", || d.varied(70, 151, 48, 14))?;
    d.click(508, 683)?;
    d.wait("whole page", || d.varied(82, 107, 120, 12))?;
    d.click(465, 683)?;
    let hidden = || Ok(!d.varied(12, 52, 220, 21)?);
    d.wait("width restored", hidden)?;
    d.xdo(&["mousemove", "--window", &preview, "140", "200"])?;
    d.xdo(&["windowsize", &preview, "400", "730"])?;
    d.wait("narrow preview focus", || Ok(d.window()? == preview))?;
    d.wait("narrow header", || d.varied(331, 8, 60, 21))?;
    d.click(312, 20)?;
    d.wait("update policy", || d.varied(12, 52, 220, 21))?;
    d.key(&["Escape"])?;
    d.wait("collapse controls", hidden)?;
    d.click(362, 20)?;
    d.wait("output options", || d.varied(12, 79, 220, 21))?;
    d.click(362, 20)?;
    d.wait("collapse output", hidden)?;
    d.xdo(&["mousemove", "--window", &preview, "140", "200"])?;
    maximize(d, &preview)?;
    d.wait("wide page", || d.varied(185, 240, 230, 200))
}

pub(super) fn diagnostics(d: &Desktop) -> Result {
    d.click(290, 20)?;
    d.wait("two localized diagnostics", || d.varied(44, 217, 92, 21))?;
    d.click(1560, 196)?;
    d.wait("unresolved marker on the paper", || {
        Ok(diagnostic(&d.pixels(310, 428, 210, 124)?))
    })?;
    d.click(290, 20)?;
    d.wait("diagnostics revisited", || d.varied(44, 217, 92, 21))?;
    d.click(154, 197)?;
    d.wait("jump to highlighted paragraph", || {
        d.varied(487, 172, 172, 21)
    })?;
    d.click(154, 20)?;
    expect_text(d, "unresolved after jump", "[[cite:NotInProject]]")?;
    let preview = float(d, "400")?;
    d.wait("compact tabs", || d.varied(331, 8, 60, 21))?;
    d.click(85, 20)?;
    d.wait("valid and invalid markers", || d.varied(122, 173, 122, 21))?;
    d.click(131, 122)?;
    d.wait("full-width details", || d.varied(318, 50, 72, 21))?;
    d.click(241, 20)?;
    d.wait("narrow diagnostics", || d.varied(41, 217, 92, 21))?;
    d.click(132, 196)?;
    d.wait("diagnostic revealed behind drawer", || {
        Ok(d.varied(122, 173, 122, 21)? && !d.varied(318, 50, 72, 21)?)
    })?;
    maximize(d, &preview)
}
