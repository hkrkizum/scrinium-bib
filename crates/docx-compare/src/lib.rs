//! Report the peak resident memory of the standalone comparison process.

/// Print peak resident size in KiB where available, after the round trip.
pub fn report_peak() {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    match peak_kib(&status) {
        Some(peak) => println!("{peak}"),
        None => println!("unavailable"),
    }
}

fn peak_kib(status: &str) -> Option<u64> {
    let mut values = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace();
    let peak = values.next()?.parse().ok()?;
    (values.next()? == "kB" && values.next().is_none()).then_some(peak)
}

#[test]
fn report_only_numeric_linux_peak_resident_kib() {
    assert_eq!(peak_kib("VmRSS: 34 kB\nVmHWM:\t63 kB\n"), Some(63));
    for text in ["VmRSS: 1 kB", "VmHWM: invalid kB", "VmHWM: 12 MB"] {
        assert_eq!(peak_kib(text), None);
    }
}
