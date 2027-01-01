use super::*;
use crate::environment::Profile;

#[test]
fn avoid_ink_from_background_and_fades() {
    assert!(!paper_selection(&[0, 0, 15].repeat(35)));
    assert!(!paper_selection(&[0, 0, 40].repeat(20)));
    assert!(paper_selection(&[0, 0, 40].repeat(21)));
    assert!(diagnostic(&[240, 175, 184].repeat(121)));
    assert!(!diagnostic(&[240, 175, 196].repeat(200)));
    assert!(!find_mark(&[230, 206, 170].repeat(41)));
    assert!(find_mark(&[250, 206, 170].repeat(11)));
}

#[test]
fn atomic_revision_changes_content_but_preserves_size_and_time() -> Result {
    let profile = Profile::new()?;
    let path = profile.root().join("original.docx");
    let original = fixtures::draft("Alpha", "")?;
    fs::write(&path, three_pages()?)?;
    let before = fs::metadata(&path)?;
    shorten(&path, &original)?;
    let after = fs::metadata(&path)?;
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified()?, after.modified()?);
    assert_ne!(fs::read(path)?, three_pages()?);
    Ok(())
}
