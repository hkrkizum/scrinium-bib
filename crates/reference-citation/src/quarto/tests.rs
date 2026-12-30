use super::publish;
use std::{
    fs,
    io::{self, Write},
};

#[test]
fn partial_writes_and_bad_staged_data_leave_no_output_or_temp_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let previous = dir.path().join("references.json");
    let destination = dir.path().join("new.json");
    fs::write(&previous, "Existing bibliography")?;
    let expected = b"[{}]";
    let full = publish(&destination, expected, |file| {
        file.write_all(b"[")?;
        Err(io::ErrorKind::StorageFull.into())
    });
    assert_eq!(
        full.err().map(|e| e.kind()),
        Some(io::ErrorKind::StorageFull)
    );
    for corrupt in [b"[{}" as &[u8], b"[12]", b"[{}] extra"] {
        assert!(publish(&destination, expected, |file| file.write_all(corrupt)).is_err());
    }
    assert!(!destination.exists());
    assert_eq!(fs::read_to_string(previous)?, "Existing bibliography");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn citation_cluster_preserves_selection_order_for_all_desktop_consumers() {
    assert_eq!(super::citation(&["b".into(), "a".into()]), "[@b; @a]");
    assert_eq!(super::citation(&["one".into()]), "[@one]");
    assert_eq!(super::citation(&[]), "");
}
