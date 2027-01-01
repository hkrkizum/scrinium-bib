//! Read-only checks on citations, aliases and declared bibliography paths.
use super::controls::{ensure, replace, restored};
use crate::{driver::Desktop, environment::Result};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

type Sample = (Vec<u8>, Vec<u8>);
fn panel_sample(
    toolbar: &[u8],
    retry: &mut Option<Instant>,
    mut shade: impl FnMut() -> Result<Vec<u8>>,
    launcher: impl FnOnce() -> Result<bool>,
    target: impl FnOnce() -> Result<Vec<u8>>,
    click: impl FnOnce() -> Result,
) -> Result<Option<Sample>> {
    let dim = shade()?;
    if dim != toolbar {
        if retry.is_some() {
            let pixels = target()?;
            if pixels.iter().any(|v| *v < 90) {
                return Ok(Some((dim, pixels)));
            }
        }
    } else if retry.is_none_or(|time| Instant::now() >= time) && launcher()? && shade()? == toolbar
    {
        // Sampling the launcher can race a delayed overlay. Only click an unobscured button.
        click()?;
        *retry = Some(Instant::now() + Duration::from_secs(1));
    }
    Ok(None)
}

fn open_panel(
    d: &Desktop,
    toolbar: &[u8],
    y: i32,
    region: (i32, i32, usize, usize),
    label: &str,
) -> Result {
    let mut retry = None;
    let (x, top, w, h) = region;
    d.wait_stable(label, || {
        panel_sample(
            toolbar,
            &mut retry,
            || d.toolbar_background(),
            || d.dark(1370, y - 7, 64, 14, 100),
            || d.pixels(x, top, w, h),
            || d.click(1390, y),
        )
    })
}

fn chapters(key: &str) -> [(&'static str, String); 3] {
    let declaration = "---\nbibliography: references.json\n---\n";
    [
        (
            "chapter.qmd",
            format!(
                "{declaration}- A\n    - [@{{{key}--\u{5c71}\u{7530}-2026}}, p. 4]\n<!-- @hidden -->\n"
            ),
        ),
        (
            "appendix.qmd",
            format!("{declaration}[-@unlisted; @{{{key}--Yamada-2026}}]\n@{key}\n"),
        ),
        (
            "different.qmd",
            format!("---\nbibliography: other.json\n---\n[@{key}]\n"),
        ),
    ]
}

fn warning(d: &Desktop, y: i32) -> Result<bool> {
    Ok(d.pixels(432, y - 7, 68, 15)?
        .as_chunks::<3>()
        .0
        .iter()
        .any(|[r, g, _]| r.saturating_sub(*g) > 125))
}

pub(super) fn start(d: &Desktop, paths: &str) -> Result {
    replace(d, paths, false)?;
    d.wait("comparison ready", || d.dark(1018, 508, 5, 10, 40))?;
    d.click(1050, 514)
}

pub(super) fn copy_row(d: &Desktop, y: i32, key: &str) -> Result {
    d.copy("pending")?;
    d.click(612, y)?;
    d.copied(&format!("cross-check row {y}"), key)
}

pub(super) fn compare(d: &Desktop, path: &Path, ridge: &str, forest: &str) -> Result {
    let folder = path.parent().ok_or("missing project directory")?;
    let before = fs::read(path)?;
    let drafts = chapters(ridge);
    for (name, text) in &drafts {
        fs::write(folder.join(name), text)?;
    }
    d.click(1413, 846)?;
    d.ink("project tab", 1370, 174, 64, 14)?;
    let toolbar = d.toolbar_background()?;
    let scan = |paths: &str| -> Result {
        open_panel(d, &toolbar, 181, (435, 367, 120, 14), "chapter input")?;
        start(d, paths)
    };
    let dismiss = || -> Result {
        d.key(&["Escape"])?;
        restored(d, &toolbar)
    };
    scan("chapter.qmd\nappendix.qmd")?;
    d.wait("unregistered key warning", || warning(d, 487))?;
    for (i, key) in ["unlisted", forest, ridge, ridge, ridge]
        .into_iter()
        .enumerate()
    {
        copy_row(d, 487 + 34 * i32::try_from(i)?, key)?;
    }
    dismiss()?;
    scan("different.qmd")?;
    d.wait("bibliography mismatch", || {
        Ok(warning(d, 432)? && warning(d, 398)?)
    })?;
    copy_row(d, 467, ridge)?;
    dismiss()?;
    open_panel(d, &toolbar, 211, (440, 353, 80, 15), "repair candidates")?;
    d.click(482, 360)?;
    d.wait("lookup result", || d.dark(1098, 346, 64, 15, 90))?;
    d.click(500, 291)?;
    d.copy("pending")?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("repair by selected key", forest)?;
    dismiss()?;
    ensure(
        fs::read(path)? == before && !folder.join("other.json").exists(),
        "Cross-check changed bibliography",
    )?;
    for (name, text) in drafts {
        ensure(
            fs::read_to_string(folder.join(name))? == text,
            "Cross-check changed manuscript",
        )?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::stable;

    #[test]
    fn never_click_through_a_delayed_sheet() -> Result {
        let mut shades = [
            "fading", "normal", "fading", "normal", "normal", "open", "open",
        ]
        .into_iter();
        let mut clicked = 0;
        let mut retry = None;
        let mut last = None;
        for expected in [false, false, false, false, true] {
            let sample = panel_sample(
                b"normal",
                &mut retry,
                || {
                    Ok(shades
                        .next()
                        .ok_or("extra toolbar sample")?
                        .as_bytes()
                        .to_vec())
                },
                || Ok(true),
                || Ok(vec![20]),
                || {
                    clicked += 1;
                    Ok(())
                },
            )?;
            assert_eq!(stable(&mut last, sample), expected);
        }
        assert_eq!(clicked, 1);
        assert!(shades.next().is_none());
        Ok(())
    }

    #[test]
    fn chapter_aliases_share_one_identifier_but_mismatched_output_is_separate() {
        let [(_, first), (_, second), (_, third)] = chapters("ridge");
        assert!(first.contains("@{ridge--\u{5c71}\u{7530}-2026}"));
        assert!(first.contains("<!-- @hidden -->"));
        assert!(second.contains("[-@unlisted; @{ridge--Yamada-2026}]\n@ridge"));
        assert!(third.contains("other.json"));
        assert_eq!(first.matches("references.json").count(), 1);
        assert_eq!(second.matches("references.json").count(), 1);
    }
}
