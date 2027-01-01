use scrinium_e2e::{
    environment::{Owned, Profile, until},
    fixtures::{citation_id, verify_copy},
};
use std::{process::Command, time::Duration};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn profiles_have_no_shared_state_or_session() -> Result {
    let a = Profile::new()?;
    let b = Profile::new()?;
    assert_ne!(a.root(), b.root());
    let vars = String::from_utf8(a.command("env").output()?.stdout)?;
    for key in [
        "HOME",
        "SCRINIUM_CONFIG_DIR",
        "XDG_CONFIG_HOME",
        "XDG_RUNTIME_DIR",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "XDG_DATA_HOME",
    ] {
        assert!(
            vars.lines()
                .any(|l| l.starts_with(&format!("{key}={}", a.root().display()))),
            "{key}"
        );
    }
    for key in [
        "DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XAUTHORITY",
        "GH_TOKEN",
        "WAYLAND_DISPLAY",
    ] {
        assert!(!vars.lines().any(|l| l.starts_with(&format!("{key}="))));
    }
    let dir = a.root().to_path_buf();
    drop(a);
    assert!(!dir.exists());
    Ok(())
}

#[test]
fn stale_wrong_and_malformed_copies_fail() -> Result {
    let key = citation_id(&(0_u8..16).collect::<Vec<_>>())?;
    assert_eq!(key, "raaaqeayeaudaocajbifqydiob4");
    assert!(citation_id(&[1; 15]).is_err());
    verify_copy("pending", &key, &key)?;
    assert!(verify_copy("pending", "pending", "pending").is_err());
    assert!(verify_copy("pending", &key, &citation_id(&[1; 16])?).is_err());
    Ok(())
}

#[test]
fn deadline_is_not_success_even_if_the_observation_finishes_late() {
    let result = until("copy", Duration::from_millis(5), || {
        std::thread::sleep(Duration::from_millis(12));
        Ok(true)
    });
    assert!(result.is_err());
}

#[test]
fn nonzero_exit_and_forced_cleanup_are_not_a_successful_close() -> Result {
    let mut bad = Owned::spawn(&mut Command::new("false"))?;
    assert!(bad.close(Duration::from_secs(1)).is_err());
    let mut stuck = Owned::spawn(Command::new("sleep").arg("10"))?;
    assert!(stuck.close(Duration::from_millis(20)).is_err());
    drop(stuck);
    Ok(())
}

#[test]
fn parity_needs_the_exact_expected_result() {
    use scrinium_e2e::parity::matches_case;
    assert!(!matches_case("pilot", true, "", false));
    assert!(!matches_case("pilot-exit", false, "setup failed", true));
    assert!(!matches_case(
        "pilot-timeout",
        false,
        "forced deadline",
        false
    ));
    assert!(!matches_case("pilot-wrong", true, "expected wrong", true));
    assert!(matches_case("pilot", true, "PASS library.pilot\n", false));
}
