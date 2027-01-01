/// Check packaged style and locale resources without opening a user library.
pub(super) fn run() -> Result<(), &'static str> {
    let count = crate::services::operations::formatting::smoke::render_examples()?;
    crate::ui::style_clipboard::check_ci().map_err(|_| "Clipboard round trip failed")?;
    println!("Citation style checks passed: {count}");
    Ok(())
}
