//! Reparent an unsaved research draft, split, resize, swap and detach.
use crate::{driver::Desktop, environment::Result};

const TAB: i32 = 81;
fn divider(d: &Desktop, x: i32) -> Result<bool> {
    let line = d.pixels(x - 1, 64, 2, 802)?;
    let first = &line[..3];
    Ok((first == [220, 227, 232] || first == [0, 70, 139])
        && line.as_chunks::<3>().0.iter().all(|p| p == first))
}
fn drag(d: &Desktop, start: i32, end: i32) -> Result {
    let window = d.window()?;
    d.xdo(&[
        "mousemove",
        "--window",
        &window,
        &start.to_string(),
        "81",
        "mousedown",
        "1",
    ])?;
    d.xdo(&[
        "mousemove",
        "--window",
        &window,
        &(start + 16).to_string(),
        "81",
        "sleep",
        "0.1",
        "mousemove",
        "--window",
        &window,
        &end.to_string(),
        "81",
    ])
    .and(d.xdo(&["mouseup", "1"]))?;
    Ok(())
}
fn search(d: &Desktop) -> Result {
    d.copy("pending")?;
    d.key(&["ctrl+f", "ctrl+a"])?;
    d.type_text("tabfocus")?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("focus after tab change", "tabfocus")?;
    d.key(&["BackSpace", "Return"])
}

pub(crate) fn exercise(d: &Desktop) -> Result {
    d.start(Some(&d.db), |d| {
        let toolbar =
            || -> Result<_> { Ok((d.pixels(44, 18, 140, 28)?, d.pixels(1415, 18, 166, 28)?)) };
        let status =
            || -> Result<bool> { Ok(d.pixels(798, 871, 4, 4)? == [234, 240, 243].repeat(16)) };
        let visible = |label: &str, x, y| d.ink(label, x, y, 48, 12);
        let active = |x, w| -> Result<bool> {
            Ok(d.pixels(x, 96, w, 1)?.iter().step_by(3).all(|r| *r < 16))
        };
        let editor = || active(90, 38);
        let library = d.window()?;
        visible("research", 64, 400)?;
        let original = toolbar()?;
        d.click(118, 405)?;
        d.wait("research window", || Ok(d.window()? != library))?;
        visible("create", 72, 58)?;
        d.click(100, 28)?;
        d.wait("folded actions", || Ok(!d.dark(72, 58, 48, 12, 171)?))?;
        d.click(100, 28)?;
        visible("restored", 72, 58)?;
        d.click(104, 66)?;
        visible("templates", 804, 239)?;
        d.type_text("Workspace")?;
        visible("unsaved name", 236, 94)?;
        d.click(23, 28)?;
        visible("draft after fold", 75, 94)?;
        d.click(1544, 875)?;
        d.wait("attached", || Ok(d.window()? == library))?;
        d.wait("global actions", || Ok(toolbar()? == original))?;
        d.wait("shared status", status)?;
        d.open_settings()?;
        d.wait("settings", || d.dark(414, 282, 3, 3, 20))?;
        d.key(&["Escape"])?;
        d.wait("retained draft", || Ok(editor()? && toolbar()? == original))?;
        visible("rail", 75, 192)?;
        d.click(22, 126)?;
        visible("sidebar", 236, 192)?;
        d.click(35, TAB)?;
        visible("library tab", 64, 434)?;
        search(d)?;
        d.click(96, TAB)?;
        d.wait("draft tab", editor)?;
        d.click(1405, TAB)?;
        d.wait("group divider", || divider(d, 800))?;
        visible("library left", 12, 73)?;
        visible("draft right", 820, 73)?;
        d.wait("status below groups", status)?;
        visible("draft group", 1037, 194)?;
        let heading = || d.pixels(60, 115, 128, 18);
        let title = heading()?;
        for x in [21, 777] {
            d.click(x, 846)?;
            d.wait("rail expanded", || Ok(heading()? != title))?;
            d.wait("unchanged divider", || divider(d, 800))?;
            d.click(x, 846)?;
            d.wait("rail collapsed", || Ok(heading()? == title))?;
        }
        d.click(825, 126)?;
        visible("right tab", 878, 194)?;
        d.wait("library group width", || divider(d, 800))?;
        d.click(825, 126)?;
        visible("right sidebar", 1037, 194)?;
        d.drag(800, 720, 380)?;
        d.wait("resized", || divider(d, 720))?;
        visible("draft resized", 957, 194)?;
        d.drag(720, 800, 380)?;
        d.wait("restored split", || divider(d, 800))?;
        d.wait("toolbar above groups", || Ok(toolbar()? == original))?;
        drag(d, 35, 926)?;
        d.wait("library right", || active(815, 30))?;
        visible("draft left", 236, 194)?;
        d.wait("toolbar after swap", || Ok(toolbar()? == original))?;
        drag(d, 840, 100)?;
        d.wait("library left", || active(12, 30))?;
        visible("draft right", 1037, 194)?;
        d.click(1550, TAB)?;
        d.wait("detached", || Ok(d.window()? != library))?;
        visible("draft restored", 236, 94)?;
        d.click(246, 100)?;
        d.copy("pending")?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        d.copied("reparented input", "Workspace")?;
        d.key(&["Escape"])?;
        visible("project list", 72, 58)?;
        d.key(&["Escape"])?;
        d.wait("popup closed", || Ok(d.window()? == library))?;
        visible("library", 64, 400)?;
        d.open_settings()?;
        d.wait("settings dialog", || d.dark(414, 282, 3, 3, 20))?;
        d.click(597, 665)?;
        d.wait("settings pinned", editor)?;
        d.key(&["Escape"])?;
        d.wait("settings closed", || Ok(!editor()?))?;
        visible("library after closing settings", 64, 400)?;
        search(d)
    })
}
