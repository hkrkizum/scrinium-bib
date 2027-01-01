//! Find, reverse lookup, scrolling and same-timestamp atomic replacement.
use super::{Desktop, Path, Result, close, fixtures, fs, open_draft_preview, preview, replace};
use std::fs::{File, FileTimes};

pub(super) fn find_mark(pixels: &[u8]) -> bool {
    pixels
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|p| p[0] > 235 && p[1] > 192 && p[2] < 196)
        .count()
        > 10
}

/// Exercise text and key navigation before and after pinning, detaching and editing.
pub fn find(d: &Desktop) -> Result {
    let path = d.home().join("add-in-free/original.docx");
    let before = fs::read(&path)?;
    let result = preview(d, &path, false, |d, library| {
        let yellow = |x, y, w| -> Result<bool> { Ok(find_mark(&d.pixels(x, y, w, 26)?)) };
        let bar = |y, visible| -> Result<bool> { Ok(d.varied(12, y, 160, 21)? == visible) };
        d.wait("formatted text before tab switch", || {
            Ok(d.varied(65, 8, 48, 24)? && d.varied(185, 309, 175, 34)?)
        })?;
        d.click(90, 20)?;
        d.wait("body", || d.varied(485, 111, 92, 21))?;
        d.key(&["ctrl+f"])?;
        d.wait("find bar", || bar(72, true))?;
        d.copy("first")?;
        d.key(&["ctrl+v", "Return"])?;
        d.wait("selected text", || yellow(485, 170, 36))?;
        d.copy("@Alpha")?;
        d.key(&["ctrl+a", "ctrl+v", "Return"])?;
        d.wait("first key", || yellow(526, 171, 28))?;
        d.key(&["Return"])?;
        d.wait("repeated key", || yellow(545, 230, 43))?;
        d.key(&["shift+Return"])?;
        d.wait("previous key", || yellow(526, 171, 28))?;
        d.key(&["Escape"])?;
        d.wait("closed find bar", || bar(72, false))?;
        d.click(1544, 875)?;
        d.wait("pinned body", || {
            Ok(d.window()? == library && d.varied(485, 209, 92, 21)?)
        })?;
        d.key(&["ctrl+f"])?;
        d.wait("find in tab", || bar(170, true))?;
        d.key(&["Escape"])?;
        d.wait("closed tab search", || bar(170, false))?;
        d.click(1550, 81)?;
        d.wait("detached body", || {
            Ok(d.window()? != library && d.varied(485, 111, 92, 21)?)
        })?;
        d.key(&["ctrl+f"])?;
        d.wait("find after detach", || bar(72, true))?;
        d.key(&["Escape"])?;
        d.wait("closed detached search", || bar(72, false))?;
        d.click(539, 123)?;
        d.wait("citation details", || d.varied(1307, 113, 165, 21))?;
        d.click(1380, 155)?;
        d.wait("reverse lookup", || yellow(526, 171, 28))?;
        d.click(134, 88)?;
        d.key(&["Escape"])?;
        d.wait("bar hidden", || bar(72, false))?;
        let extra = "<w:p><w:r><w:t>.</w:t></w:r></w:p>".repeat(90)
            + "<w:p><w:r><w:t>Only the latest change reaches this far across the page.</w:t></w:r></w:p>";
        replace(&path, &fixtures::revision(&extra)?)?;
        d.wait("follow last edit", || d.varied(700, 746, 100, 38))?;
        d.key(&["ctrl+f"])?;
        d.wait("reopened find bar", || bar(72, true))?;
        d.click(1550, 85)?;
        d.wait("unused key", || d.varied(15, 111, 60, 21))?;
        d.key(&["Escape"])?;
        d.wait("unused list closed", || Ok(!d.varied(15, 111, 60, 21)?))
    });
    result.and(fs::write(path, before).map_err(Into::into))
}

pub(super) fn three_pages() -> Result<Vec<u8>> {
    fixtures::draft(
        "Alpha",
        r#"<w:p><w:r><w:br w:type="page"/><w:t>Second sheet.</w:t></w:r></w:p>
<w:p><w:r><w:br w:type="page"/><w:t>Only on this third page is there enough text to extend beyond the midpoint of the page.</w:t></w:r></w:p>"#,
    )
}

pub(super) fn shorten(path: &Path, original: &[u8]) -> Result {
    let metadata = fs::metadata(path)?;
    let saved = path.with_file_name("shorter.docx");
    let bytes = fixtures::pad_zip(original, metadata.len().try_into()?)?;
    fs::write(&saved, bytes)?;
    File::options().write(true).open(&saved)?.set_times(
        FileTimes::new()
            .set_accessed(metadata.accessed()?)
            .set_modified(metadata.modified()?),
    )?;
    fs::rename(saved, path)?;
    let changed = fs::metadata(path)?;
    if metadata.len() != changed.len() || metadata.modified()? != changed.modified()? {
        return Err("Atomic save must preserve size and timestamp".into());
    }
    Ok(())
}

/// Exercise page navigation, saved zoom and reload without file-system notifications.
pub fn scroll(d: &Desktop) -> Result {
    let path = d.home().join("add-in-free/original.docx");
    let before = fs::read(&path)?;
    fs::write(&path, three_pages()?)?;
    let result = preview(d, &path, true, |d, library| {
        let third = || d.varied(920, 223, 150, 91);
        let first = || Ok(d.varied(185, 320, 160, 105)? && !third()?);
        let actual = || d.varied(758, 136, 139, 63);
        d.wait("first sheet", first)?;
        d.copy("pending")?;
        d.key(&["ctrl+g"])?;
        d.wait("current page selected", || {
            d.key(&["ctrl+c"])?;
            Ok(d.clipboard()? == "1")
        })?;
        d.key(&["3", "Return"])?;
        d.wait("page number jump", third)?;
        d.key(&["Page_Up"])?;
        d.wait("up one sheet", || {
            Ok(d.varied(185, 223, 210, 91)? && !first()? && !third()?)
        })?;
        d.key(&["Page_Down"])?;
        d.wait("down one sheet", third)?;
        let preview = d.window()?;
        d.xdo(&["mousemove", "--window", &preview, "250", "255"])?;
        d.xdo(&["click", "--repeat", "4", "5"])?;
        d.wait("scroll the page", || Ok(!third()?))?;
        d.xdo(&["click", "--repeat", "4", "4"])?;
        d.wait("return to the same line", third)?;
        d.key(&["ctrl+0"])?;
        d.wait("actual size", actual)?;
        close(d, library)?;
        open_draft_preview(d, library)?;
        d.wait("remember page and zoom", actual)?;
        d.click(1529, 844)?;
        d.wait("fit width", third)?;
        shorten(&path, &before)?;
        d.wait("shorter revision returns to first sheet", first)
    });
    result.and(fs::write(path, before).map_err(Into::into))
}
