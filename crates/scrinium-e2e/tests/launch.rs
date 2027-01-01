use scrinium_e2e::environment::{Profile, Result};

#[test]
fn only_named_fixture_overrides_below_the_suite_home_are_allowed() -> Result {
    let profile = Profile::new()?;
    let path = profile.root().join("analysis/settings");
    let config = path.to_str().ok_or("fixture path")?;
    let mut app = profile.command("env");
    profile.override_app(
        &mut app,
        &[
            ("SCRINIUM_CONFIG_DIR", config),
            ("SCRINIUM_PERF_TRACE", config),
            ("SCRINIUM_TEST_NO_WATCH", "1"),
        ],
    )?;
    let printed = String::from_utf8(app.output()?.stdout)?;
    assert!(printed.contains(config));
    assert!(printed.contains("SCRINIUM_TEST_NO_WATCH=1"));
    for setting in [
        ("DISPLAY", ":0"),
        ("SCRINIUM_PERF_TRACE", "/outside"),
        ("SCRINIUM_CONFIG_DIR", "/outside"),
        ("SCRINIUM_TEST_NO_WATCH", "abc"),
    ] {
        assert!(profile.override_app(&mut app, &[setting]).is_err());
    }
    Ok(())
}

#[test]
fn a_missing_frame_resets_the_stability_window() {
    let mut observed = None;
    for (i, sample) in [
        None,
        None,
        Some("partial"),
        None,
        Some("ready"),
        Some("ready"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(scrinium_e2e::driver::stable(&mut observed, sample), i == 5);
    }
}
