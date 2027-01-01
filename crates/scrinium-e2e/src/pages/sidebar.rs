//! Context-menu tag assignment and column state on both sidebar layouts.
use crate::{driver::Desktop, environment::Result, fixtures::read_db};
use toml::Value;
fn tag(d: &Desktop, name: &str, y: i32) -> Result {
    d.right_click(89, 101)?;
    d.ink("create tag", 108, 176, 70, 10)?;
    d.click(142, 181)?;
    d.ink("tag form", 57, 837, 14, 8)?;
    d.type_text(name)?;
    d.click(80, 846)?;
    d.wait("icon and pencil", || {
        Ok(d.dark(19, y - 7, 16, 8, 100)? && d.dark(188, y - 7, 22, 21, 100)?)
    })
}
fn rail(d: &Desktop) -> Result {
    d.click(21, 846)?;
    d.wait("tag on rail", || {
        Ok(!d.dark(48, 177, 56, 12, 100)? && d.dark(14, 191, 17, 10, 100)?)
    })?;
    d.right_click(24, 198)?;
    d.ink("rename menu", 38, 256, 66, 12)?;
    d.click(67, 262)?;
    d.ink("rename form", 57, 837, 14, 8)
}
fn order(d: &Desktop) -> Result<Option<Value>> {
    let table: Value = toml::from_str(&std::fs::read_to_string(d.db.with_extension("toml"))?)?;
    Ok(table
        .get("list")
        .ok_or("missing list configuration")?
        .get("tag_order")
        .cloned())
}
pub(crate) fn sidebar(d: &Desktop) -> Result {
    d.start(Some(&d.db),|d|{
        let db=read_db(&d.db)?;
        d.ink("first work",500,255,42,17)?;
        tag(d,"focus",351)?;
        d.click(58,316)?;
        d.wait("fold tags",||Ok(!d.dark(188,344,22,21,100)?))?;
        d.click(72,231)?;
        d.wait("both folded",||Ok(d.dark(188,270,22,14,100)?&&!d.dark(188,308,22,21,100)?))?;
        d.click(72,231)?;
        d.wait("collections",||Ok(d.dark(188,308,22,16,100)?&&!d.dark(188,344,22,21,100)?))?;
        d.click(198,316)?;
        d.wait("add tag",||Ok(d.dark(19,344,16,8,100)?&&d.dark(57,837,14,8,100)?))?;
        d.click(182,846)?;
        d.ink("form dismissed",188,344,22,21)?;
        d.click(286,265)?;
        d.ink("checked",280,258,8,8)?;
        d.right_click(82,353)?;
        d.ink("assign",94,482,124,10)?;
        d.click(156,486)?;
        let assigned=|name:&str|->Result<bool>{
            let mut query=db.prepare("SELECT w.citation_key FROM work_labels wl JOIN labels l ON wl.label_id=l.id JOIN works w ON wl.work_id=w.id WHERE l.kind='tag' AND l.name=?")?;
            let keys=query.query_map([name],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(keys==["ridge"])
        };
        d.wait("assigned",||assigned("focus"))?;
        d.ink("selection cleared",188,344,22,21)?;
        rail(d)?;
        d.key(&["ctrl+a"])?;
        d.type_text("review")?;
        d.click(80,846)?;
        d.wait("renamed",||assigned("review"))?;
        d.ink("rename complete",188,344,22,21)?;
        tag(d,"zebra",391)?;
        let id=|name:&str|db.query_row("select id from labels where kind='tag' and name=?",[name],|r|r.get::<_,i64>(0));
        let expected=Value::Array(vec![Value::Integer(id("zebra")?),Value::Integer(id("review")?)]);
        d.right_click(82,353)?;
        d.ink("move to bottom",94,629,90,12)?;
        d.click(135,635)?;
        d.wait("manual order",||Ok(order(d)?.as_ref()==Some(&expected)))
    })?;
    d.start(Some(&d.db), |d| {
        d.ink("reloaded", 188, 384, 22, 21)?;
        rail(d)?;
        d.copy("pending")?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        d.copied("ordered rail tag", "zebra")?;
        d.click(182, 846)?;
        d.ink("expanded", 188, 384, 22, 21)?;
        d.right_click(82, 353)?;
        d.ink("name order", 94, 657, 112, 12)?;
        d.click(135, 663)?;
        d.wait("manual order reset", || Ok(order(d)?.is_none()))
    })
}
