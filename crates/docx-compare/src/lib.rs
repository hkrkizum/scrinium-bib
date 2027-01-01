//! Report the peak resident memory of the standalone comparison process.

/// Print peak resident size in KiB where available, after the round trip.
pub fn report_peak() {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next());
    println!("{}", peak.unwrap_or("unavailable"));
}
