//! Offline D-Bus header compatibility for the 5.x dependency used by GPUI.
#![cfg(target_os = "linux")]

use zbus::{
    message::{Flags, Header},
    zvariant::{
        LE,
        serialized::{Context, Data},
    },
};

fn header(flags: u8, field: u8) -> Data<'static, 'static> {
    // A method return with a uint32 extension followed by the reply serial.
    let bytes = vec![
        b'l', 2, flags, 1, 0, 0, 0, 0, 1, 0, 0, 0, 16, 0, 0, 0, field, 1, b'u', 0, 11, 0, 0, 0, 5,
        1, b'u', 0, 42, 0, 0, 0,
    ];
    Data::new(bytes, Context::new_dbus(LE, 0))
}

#[test]
fn extension_field_preserves_the_next_field() -> Result<(), zbus::zvariant::Error> {
    let data = header(0, 42);
    let (decoded, used) = data.deserialize::<Header<'_>>()?;
    assert_eq!(used, data.len());
    assert_eq!(decoded.reply_serial().map(|s| s.get()), Some(42));
    Ok(())
}

#[test]
fn extension_flag_preserves_known_flags() -> Result<(), zbus::zvariant::Error> {
    let data = header(0x81, 9);
    let (decoded, _) = data.deserialize::<Header<'_>>()?;
    assert!(decoded.primary().flags().contains(Flags::NoReplyExpected));
    Ok(())
}

#[test]
fn invalid_field_code_and_wrong_type_still_fail() {
    for code in [0, 1] {
        assert!(header(0, code).deserialize::<Header<'_>>().is_err());
    }
}
