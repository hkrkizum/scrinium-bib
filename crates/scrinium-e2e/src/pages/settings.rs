//! Preferences, palette, notices and keyboard bindings.
use crate::{driver::Desktop, environment::Result};
use std::{fs, path::Path};

fn read(d: &Desktop, key: &str, fallback: &str) -> Result<String> {
    if !d.config.exists() {
        return Ok(fallback.to_owned());
    }
    let settings: toml::Table = toml::from_str(&fs::read_to_string(&d.config)?)?;
    Ok(settings
        .get(key)
        .and_then(toml::Value::as_str)
        .unwrap_or(fallback)
        .to_owned())
}

fn blue(d: &Desktop, x: i32, y: i32, delta: u8) -> Result<bool> {
    let p = d.pixels(x, y, 1, 1)?;
    Ok(p[2].saturating_sub(p[0]) > delta)
}

pub(crate) fn theme(d: &Desktop) -> Result {
    let selected = |x, y| blue(d, x, y, 85);
    let choose = |dark| -> Result {
        d.open_settings()?;
        d.wait("settings", || selected(414, 282))?;
        d.click(466, 429)?;
        d.wait("display", || selected(414, 429))?;
        d.click(if dark { 851 } else { 791 }, 439)?;
        d.wait("theme", || selected(if dark { 826 } else { 769 }, 439))
    };
    let saved = || read(d, "theme", "");
    let light = || -> Result<bool> { Ok(d.toolbar_background()? == [255; 27]) };
    let dark = || -> Result<bool> { Ok(d.toolbar_background()? == [27, 39, 53].repeat(9)) };
    let tools = |y| d.dark(441, y, 108, 14, 100);
    d.start(Some(&d.db), |d| {
        d.wait("light toolbar", light)?;
        choose(true)?;
        d.wait("tools", || tools(534))?;
        d.click(453, 509)?;
        d.wait("tools folded", || Ok(!tools(534)? && selected(414, 429)?))?;
        d.click(453, 252)?;
        d.wait("both folded", || Ok(!selected(414, 429)?))?;
        d.click(453, 293)?;
        d.wait("tools below heading", || tools(318))?;
        d.click(453, 252)?;
        d.wait("both restored", || Ok(selected(414, 429)? && tools(534)?))?;
        if !selected(826, 439)? {
            return Err("theme lost while folding navigation".into());
        }
        d.click(1146, 668)?;
        d.wait("theme cancelled", || Ok(light()? && !selected(414, 429)?))?;
        if !saved()?.is_empty() {
            return Err("cancelled theme was saved".into());
        }
        choose(true)?;
        d.click(1044, 665)?;
        d.wait("dark saved", || Ok(saved()? == "dark"))?;
        d.wait("dark toolbar", dark)
    })?;
    d.start(Some(&d.db), |d| {
        d.wait("restored dark toolbar", dark)?;
        choose(false)?;
        d.click(1044, 665)?;
        d.wait("light reset", || Ok(light()? && saved()?.is_empty()))
    })
}

pub(crate) fn font(d: &Desktop) -> Result {
    let family = "BIZ UDGothic";
    let saved = || read(d, "font_family", "");
    let header = || d.pixels(90, 18, 112, 28);
    let active = || d.dark(414, 429, 3, 3, 20);
    let choose = || -> Result {
        d.open_settings()?;
        d.wait("settings", || d.dark(414, 282, 3, 3, 20))?;
        d.click(466, 429)?;
        d.wait("display", active)?;
        let sample = d.pixels(870, 316, 205, 22)?;
        d.click(916, 291)?;
        d.wait("fonts", || d.dark(774, 344, 65, 14, 120))?;
        d.click(893, 319)?;
        d.type_text(family)?;
        d.wait("filtered", || d.dark(856, 344, 24, 14, 150))?;
        d.click(805, 352)?;
        d.wait("sample", || {
            Ok(d.dark(772, 356, 23, 16, 120)? && d.pixels(870, 316, 205, 22)? != sample)
        })
    };
    let (original, changed) = d.start(None, |d| {
        let original = header()?;
        for escape in [false, true] {
            choose()?;
            if escape {
                d.key(&["Escape"])?
            } else {
                d.click(1146, 668)?
            }
            d.wait("font cancelled", || Ok(!active()? && header()? == original))?;
            if !saved()?.is_empty() {
                return Err("cancelled font saved".into());
            }
        }
        choose()?;
        d.click(1044, 665)?;
        d.wait("saved", || Ok(saved()? == family))?;
        d.wait("closed", || Ok(!active()?))?;
        d.wait("changed font", || Ok(header()? != original))?;
        Ok((original, header()?))
    })?;
    d.start(Some(&d.db), |d| {
        d.wait("restored font", || Ok(header()? == changed))
    })?;
    let missing = "Unavailable Scrinium Test Font";
    fs::write(
        &d.config,
        fs::read_to_string(&d.config)?.replace(family, missing),
    )?;
    d.start(Some(&d.db), |d| {
        d.wait("fallback", || Ok(header()? == original))
    })?;
    if saved()? != missing {
        return Err("fallback erased preference".into());
    }
    Ok(())
}

fn palette(d: &Desktop) -> Result<bool> {
    d.dark(492, 226, 185, 22, 100)
}

pub(crate) fn language(d: &Desktop) -> Result {
    let header = || d.pixels(243, 22, 64, 18);
    let selected = |x, y| blue(d, x, y, 70);
    let choose = |x| -> Result {
        d.open_settings()?;
        d.wait("general", || selected(414, 282))?;
        d.click(x, 260)?;
        d.wait("staged", || selected(x - 22, 254))
    };
    let closed = || d.wait("settings closed", || Ok(!selected(414, 282)?));
    let saved = || read(d, "language", "ja");
    let project = |query: &str| -> Result {
        let form = || -> Result<bool> {
            Ok(d.pixels(514, 466, 80, 42)?
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|p| p[2].saturating_sub(p[0]) > 90)
                .count()
                > 500)
        };
        d.key(&["ctrl+shift+p"])?;
        d.wait("palette", || palette(d))?;
        d.copy(query)?;
        d.key(&["ctrl+v", "Return"])?;
        d.wait("first result", form)?;
        d.key(&["Escape"])?;
        d.wait("cancel project", || Ok(!form()?))
    };
    let (ja, en) = d.start(Some(&d.db), |d| {
        let ja = header()?;
        project("create new pro")?;
        d.key(&["ctrl+f"])?;
        d.type_text("preserved")?;
        choose(864)?;
        d.key(&["Escape"])?;
        closed()?;
        d.wait("cancel language", || Ok(header()? == ja))?;
        if saved()? != "ja" {
            return Err("cancel changed language".into());
        }
        choose(864)?;
        d.click(1044, 665)?;
        d.wait("English", || Ok(saved()? == "en"))?;
        closed()?;
        d.wait("live switch", || Ok(header()? != ja))?;
        d.key(&["ctrl+f", "ctrl+c"])?;
        d.copied("search preserved", "preserved")?;
        let en = header()?;
        project("nwprj")?;
        Ok((ja, en))
    })?;
    d.start(Some(&d.db), |d| {
        d.wait("English restored", || Ok(header()? == en))?;
        project("\u{65b0}\u{898f}\u{30d7}\u{30ed}\u{30b8}\u{30a7}\u{30af}\u{30c8}")?;
        choose(794)?;
        d.click(1044, 665)?;
        d.wait("Japanese saved", || Ok(saved()? == "ja"))?;
        closed()?;
        d.wait("Japanese restored", || Ok(header()? == ja))
    })
}

pub(crate) fn licenses(d: &Desktop) -> Result {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = fs::read_to_string(root.join("LICENSE"))?;
    let csl = fs::read_to_string(root.join("crates/reference-citation/assets/NOTICE.txt"))?;
    d.start(Some(&d.db), |d| {
        let copy = || -> Result<String> {
            d.copy("pending")?;
            d.click(1245, 196)?;
            d.clipboard()
        };
        let header = d.toolbar_background()?;
        d.click(237, 31)?;
        d.ink("license menu", 246, 150, 102, 12)?;
        d.click(290, 156)?;
        d.wait("application license", || Ok(copy()? == app))?;
        d.click(440, 272)?;
        d.wait("citation notices", || {
            d.copy("pending")?;
            d.click(803, 370)?;
            d.key(&["ctrl+a", "ctrl+c"])?;
            Ok(d.clipboard()? == csl)
        })?;
        d.click(440, 241)?;
        d.wait("reselected application", || Ok(copy()? == app))?;
        d.click(450, 196)?;
        d.type_text("cSl")?;
        d.wait("filtered citation", || Ok(copy()? == csl))?;
        d.click(450, 196)?;
        d.key(&["ctrl+a"])?;
        d.type_text("foxit")?;
        d.wait("PDF font credits", || {
            let text = copy()?;
            Ok(text.contains("Foxit Software Inc.")
                && text.contains("Copyright 2014 PDFium Authors."))
        })?;
        d.key(&["Escape"])?;
        d.wait("closed licenses", || Ok(d.toolbar_background()? == header))
    })
}

pub(crate) fn commands(d: &Desktop) -> Result {
    let path = d.config.with_file_name("shortcuts.toml");
    fs::create_dir_all(path.parent().ok_or("missing directory")?)?;
    let bad = "[bindings]\nfind = \"Ctrl+S\"\n";
    fs::write(&path, bad)?;
    d.start(None, |d| {
        d.key(&["ctrl+shift+p"])?;
        d.wait("invalid preferences", || palette(d))?;
        d.key(&["Escape"])
    })?;
    if fs::read_to_string(&path)? != bad {
        return Err("invalid preferences overwritten".into());
    }
    fs::remove_file(&path)?;
    let recording = || d.dark(493, 386, 180, 30, 100);
    let open = || -> Result {
        d.key(&["ctrl+shift+p"])?;
        d.wait("palette", || palette(d))?;
        d.type_text("remap")?;
        d.key(&["Return"])?;
        d.wait("mapping", || palette(d))?;
        d.type_text("focus")?;
        d.key(&["Return"])?;
        d.wait("recording", recording)
    };
    let close = || -> Result {
        d.wait("recording ended", || palette(d))?;
        d.key(&["Escape"])?;
        d.wait("editor closed", || Ok(!palette(d)?))
    };
    let assignment = || -> Result<String> {
        if !path.is_file() {
            return Ok(String::new());
        }
        Ok(fs::read_to_string(&path)?)
    };
    d.start(None, |d| {
        open()?;
        d.key(&["ctrl+s", "Return"])?;
        if path.exists() || !recording()? {
            return Err("conflict accepted".into());
        }
        d.key(&["BackSpace", "ctrl+k", "ctrl+f", "Return"])?;
        d.wait("assignment saved", || {
            Ok(assignment()?.contains("find = \"Ctrl+K Ctrl+F\""))
        })?;
        close()
    })?;
    d.start(Some(&d.db), |d| {
        let strip = || d.pixels(130, 871, 120, 14);
        let initial = strip()?;
        d.key(&["ctrl+k"])?;
        d.wait("pending chord", || d.dark(130, 871, 120, 14, 120))?;
        d.key(&["Escape"])?;
        d.wait("cleared", || Ok(strip()? == initial))?;
        d.key(&["ctrl+shift+p"])?;
        d.wait("palette search", || palette(d))?;
        d.type_text("search find focus")?;
        d.key(&["Return"])?;
        d.wait(
            "focus",
            || Ok(!palette(d)? && d.dark(84, 871, 55, 14, 120)?),
        )?;
        d.type_text("persisted")?;
        d.key(&["ctrl+k", "ctrl+f", "ctrl+c"])?;
        d.copied("saved chord", "persisted")?;
        d.key(&["ctrl+k", "ctrl+s"])?;
        d.wait("help", || d.dark(450, 280, 400, 55, 80))?;
        d.key(&["Escape"])?;
        d.wait("help closed", || Ok(!d.dark(450, 280, 400, 55, 101)?))?;
        open()?;
        d.key(&["ctrl+f", "Return"])?;
        d.wait(
            "assignment restored",
            || Ok(!assignment()?.contains("find")),
        )?;
        close()
    })
}
