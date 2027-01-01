//! Library popovers, sort rules and saved filters.
use crate::{driver::Desktop, environment::Result, fixtures::read_db};
use std::fs;
use toml::Value;

pub(crate) fn shortcuts(d: &Desktop) -> Result {
    let background = || d.pixels(310, 300, 120, 30);
    let empty = background()?;
    d.click(1572, 31)?;
    d.wait("keyboard shortcuts", || {
        Ok(d.dark(365, 260, 380, 75, 100)? && d.dark(800, 260, 380, 75, 100)?)
    })?;
    d.key(&["Escape"])?;
    d.wait("shortcut backdrop cleared", || Ok(background()? == empty))
}

pub(crate) fn cancel_trash(d: &Desktop) -> Result {
    for key in [Some("Escape"), Some("Return"), None] {
        d.right_click(540, 265)?;
        d.wait("trash menu", || d.dark(552, 524, 80, 12, 80))?;
        d.click(607, 529)?;
        let danger = || -> Result<bool> {
            let rgb = d.pixels(846, 471, 1, 1)?;
            Ok(rgb[0].saturating_sub(rgb[2]) > 100)
        };
        d.wait("confirmation on left", danger)?;
        if let Some(key) = key {
            d.key(&[key])?
        } else {
            d.click(995, 483)?
        }
        d.wait("confirmation dismissed", || Ok(!danger()?))?;
    }
    let count: i64 =
        read_db(&d.db)?.query_row("select count(*) from trash", [], |row| row.get(0))?;
    if count != 0 {
        return Err("cancel moved a reference into trash".into());
    }
    Ok(())
}

fn settings(d: &Desktop) -> Result<Value> {
    let path = d.db.with_extension("toml");
    if !path.exists() {
        return Ok(Value::Table(toml::Table::new()));
    }
    Ok(toml::from_str(&fs::read_to_string(path)?)?)
}

pub(crate) fn sort(d: &Desktop, a: &str, b: &str) -> Result {
    let top = |label: &str, expected: &str| {
        d.wait(label, || {
            d.copy("pending")?;
            d.click(540, 265)?;
            d.key(&["ctrl+c"])?;
            Ok(d.clipboard()? == expected)
        })
    };
    top("registration order", a)?;
    d.click(1260, 31)?;
    d.ink("key actions", 1242, 381, 75, 12)?;
    d.click(1260, 387)?;
    d.copied("Quarto citation", &format!("[@{a}]"))?;
    d.right_click(540, 297)?;
    d.ink("row menu", 551, 402, 68, 10)?;
    d.click(610, 406)?;
    d.copied("context row", b)?;
    d.key(&["ctrl+c"])?;
    d.copied("unchanged selection", a)?;
    d.ink("preview title", 1222, 287, 46, 12)?;
    d.right_click(1248, 292)?;
    d.ink("field menu", 1261, 304, 102, 12)?;
    d.click(1330, 310)?;
    d.copied("title", "alpine")?;
    d.drag(1221, 1253, 292)?;
    d.key(&["ctrl+c"])?;
    d.wait("partial title", || Ok(d.clipboard()? != "alpine"))?;
    let selected = d.clipboard()?;
    if selected.is_empty() || !"alpine".contains(&selected) {
        return Err("unexpected title selection".into());
    }
    d.copy("pending")?;
    d.right_click(1239, 292)?;
    d.ink("selection menu", 1250, 340, 98, 10)?;
    d.click(1322, 310)?;
    d.copied("partial selection", &selected)?;
    let order = || d.pixels(355, 192, 125, 19);
    let initial = order()?;
    d.drag(649, 684, 232)?;
    d.wait("title width without sorting", || {
        Ok(settings(d)?
            .get("list")
            .and_then(|s| s.get("columns"))
            .and_then(Value::as_array)
            .is_some_and(|cols| {
                cols.iter().any(|c| {
                    c.get("name").and_then(Value::as_str) == Some("title")
                        && c.get("width").and_then(Value::as_integer) == Some(189)
                })
            }))
    })?;
    if order()? != initial {
        return Err("resize changed active sort".into());
    }
    d.click(528, 233)?;
    d.wait("title order", || Ok(order()? != initial))?;
    d.click(528, 233)?;
    top("descending", b)?;
    d.key(&["ctrl+0"])?;
    top("reset", a)?;
    change_sort(d)?;
    top("secondary sort", b)?;
    d.right_click(528, 233)?;
    d.ink("heading menu", 542, 452, 90, 10)?;
    d.click(610, 457)?;
    d.wait("order editor", || d.dark(910, 553, 5, 10, 40))?;
    // GPUI binds the direction button to the column in the last painted row.
    // A click issued before the promoted row is rendered can reverse the year.
    let title = || d.pixels(600, 390, 135, 20);
    d.wait_stable("initial sort priorities", || Ok(Some(title()?)))?;
    let old = title()?;
    d.click(973, 442)?;
    d.wait_stable("title promoted", || {
        let row = title()?;
        Ok((old != row).then_some(row))
    })?;
    let arrow = || d.pixels(786, 390, 80, 20);
    let initial_arrow = arrow()?;
    d.click(806, 400)?;
    d.wait_stable("direction reversed", || {
        let row = arrow()?;
        Ok((initial_arrow != row).then_some(row))
    })?;
    d.click(923, 558)?;
    top("promoted ascending", a)?;
    d.key(&["ctrl+0"])?;
    d.wait("registration order", || Ok(order()? == initial))
}

fn change_sort(d: &Desktop) -> Result {
    d.click(377, 233)?;
    d.shift_click(528, 233)?;
    d.shift_click(528, 233)
}
fn panel(d: &Desktop) -> Result {
    d.click(89, 181)?;
    d.ink("saved views", 446, 318, 75, 25)
}
fn active(d: &Desktop) -> Result<bool> {
    d.dark(1113, 94, 5, 2, 40)
}

fn validate_view(v: &Value) -> Result {
    let filters = v
        .get("views")
        .and_then(|v| v.get("Draft"))
        .and_then(|v| v.get("filters"))
        .ok_or("missing saved filters")?;
    for (key, value) in [
        ("term", "boreal"),
        ("field", "title"),
        ("pdf", "without"),
        ("sort", "column_year_descending,column_title_descending"),
    ] {
        if filters.get(key).and_then(Value::as_str) != Some(value) {
            return Err(format!("expected {key}={value}, observed {filters:?}").into());
        }
    }
    Ok(())
}
pub(crate) fn save(d: &Desktop) -> Result {
    d.click(1118, 103)?;
    d.ink("PDF choices", 1081, 210, 60, 12)?;
    d.click(1118, 216)?;
    d.wait("PDF active", || active(d))?;
    d.ink("matching title", 500, 255, 42, 17)?;
    change_sort(d)?;
    panel(d)?;
    d.click(887, 510)?;
    d.wait("input", || d.dark(1023, 502, 6, 5, 40))?;
    d.type_text("Draft")?;
    d.click(1043, 510)?;
    d.wait("saved view", || {
        Ok(settings(d)?
            .get("views")
            .and_then(|v| v.get("Draft"))
            .is_some())
    })?;
    validate_view(&settings(d)?)?;
    d.key(&["Escape"])
}
pub(crate) fn reopen(d: &Desktop, first: &str, second: &str) -> Result {
    let top = |expected: &str| {
        d.wait("first row", || {
            d.key(&["ctrl+f", "Down", "ctrl+c"])?;
            Ok(d.clipboard()? == expected)
        })
    };
    d.copy("unselected")?;
    top(first)?;
    if active(d)? {
        return Err("prematurely active filter".into());
    }
    panel(d)?;
    d.click(494, 510)?;
    d.ink("view list", 459, 534, 68, 20)?;
    d.click(490, 545)?;
    d.wait("view selected", || d.dark(940, 596, 8, 5, 40))?;
    d.click(984, 605)?;
    d.wait("PDF restored", || active(d))?;
    top(second)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_saved_name_alone_cannot_satisfy_the_view_check() -> Result {
        let invalid: Value = toml::from_str("[views.Draft.filters]\nterm='boreal'")?;
        assert!(validate_view(&invalid).is_err());
        Ok(())
    }
}
