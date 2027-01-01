//! Process and descendant accounting, keyed by PID and birth time.
use crate::environment::Result;
use nix::unistd::{SysconfVar, sysconf};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    time::Instant,
};

fn stat(pid: u32) -> io::Result<Vec<String>> {
    let raw = fs::read(format!("/proc/{pid}/stat"))?;
    let row = raw.rsplitn(2, |b| *b == b')').next().unwrap_or_default();
    let fields = String::from_utf8_lossy(row)
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if fields.len() < 20 {
        return Err(io::Error::other("truncated proc stat"));
    }
    Ok(fields)
}
fn transient(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(nix::errno::Errno::ESRCH as i32)
}
fn load(pid: u32, ticks: f64) -> Result<Value> {
    let fields = stat(pid)?;
    let proc = format!("/proc/{pid}");
    let status = fs::read(format!("{proc}/status"))?;
    let mem = |name: &str| {
        String::from_utf8_lossy(&status)
            .lines()
            .find_map(|line| {
                line.strip_prefix(name)?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
            .and_then(|n| n.checked_mul(1024))
    };
    let after = stat(pid)?;
    if fields[19] != after[19] {
        return Err(io::Error::from(io::ErrorKind::NotFound).into());
    }
    Ok(
        json!({"pid":pid,"state":after[0],"birth":fields[19].parse::<u64>()?,
    "rss_bytes":mem("VmRSS:"),"anon_bytes":mem("RssAnon:"),
    "threads":fields[17].parse::<u64>()?,
    "cpu_seconds":(fields[11].parse::<u64>()?+fields[12].parse::<u64>()?) as f64/ticks}),
    )
}
type Zombies = BTreeMap<(u32, u64), u32>;
// Only defunct processes can be cached. An inode change invalidates a recycled PID.
fn child_map(previous: &mut Zombies) -> Result<Option<BTreeMap<u32, Vec<u32>>>> {
    use std::os::unix::fs::DirEntryExt;
    if std::path::Path::new(&format!("/proc/self/task/{}/children", std::process::id())).is_file() {
        return Ok(None);
    }
    let mut map = BTreeMap::<u32, Vec<u32>>::new();
    let mut pending = Zombies::new();
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let key = (pid, entry.ino());
        let (parent, dead) = if let Some(p) = previous.get(&key) {
            (*p, true)
        } else {
            let bytes = match fs::read(entry.path().join("stat")) {
                Ok(raw) => raw,
                Err(e) if transient(&e) || e.kind() == io::ErrorKind::PermissionDenied => continue,
                Err(e) => return Err(e.into()),
            };
            let tail =
                std::str::from_utf8(bytes.rsplit(|b| *b == b')').next().ok_or("process stat")?)?;
            let mut fields = tail.split_ascii_whitespace();
            let dead = fields.next() == Some("Z");
            (fields.next().ok_or("missing parent")?.parse()?, dead)
        };
        if dead {
            pending.insert(key, parent);
        }
        map.entry(parent).or_default().push(pid);
    }
    *previous = pending;
    Ok(Some(map))
}
fn children(pid: u32, map: &Option<BTreeMap<u32, Vec<u32>>>) -> Result<Vec<u32>> {
    if let Some(m) = map {
        return Ok(m.get(&pid).cloned().unwrap_or_default());
    }
    let mut ids = BTreeSet::new();
    let tasks = match fs::read_dir(format!("/proc/{pid}/task")) {
        Ok(entries) => entries,
        Err(e) if transient(&e) => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    for task in tasks {
        match fs::read_to_string(task?.path().join("children")) {
            Ok(text) => {
                for id in text.split_whitespace() {
                    ids.insert(id.parse::<u32>()?);
                }
            }
            Err(e) if transient(&e) => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(ids.into_iter().collect())
}
fn number(row: &Value, key: &str) -> Result<u64> {
    row[key]
        .as_u64()
        .ok_or_else(|| format!("missing {key}").into())
}

/// Owned application and any observed descendants, including orphaned workers.
pub struct Session {
    pid: u32,
    birth: u64,
    ticks: f64,
    start: Instant,
    seen: BTreeSet<(u32, u64)>,
    cached: Zombies,
    peak_rss: u64,
    peak_anon: u64,
}
impl Session {
    /// Take a birth-time witness before the first timed sample.
    pub fn new(pid: u32) -> Result<Self> {
        let ticks = sysconf(SysconfVar::CLK_TCK)?
            .filter(|n| *n > 0)
            .ok_or("clock ticks")? as f64;
        let birth = number(&load(pid, ticks)?, "birth")?;
        Ok(Self {
            pid,
            birth,
            ticks,
            start: Instant::now(),
            seen: BTreeSet::new(),
            cached: Zombies::new(),
            peak_rss: 0,
            peak_anon: 0,
        })
    }
    /// End warmup without losing track of processes or memory peaks.
    pub fn restart_clock(&mut self) {
        self.start = Instant::now();
    }
    /// Collect one observation. Null child memory remains unknown even in totals.
    pub fn sample(&mut self) -> Result<Value> {
        let map = child_map(&mut self.cached)?;
        let ticks = self.ticks;
        // Linux can revoke access to /proc/<pid>/fd during exit before stat
        // reports Z. Only the root contributes an FD metric. Read it before
        // observe checks that the root still has the expected birth time.
        let fd = fs::read_dir(format!("/proc/{}/fd", self.pid))?
            .try_fold(0usize, |n, entry| entry.map(|_| n + 1))?;
        let mut row = self.observe(
            |p| match load(p, ticks) {
                Ok(row) => Ok(Some(row)),
                Err(e) if e.downcast_ref::<io::Error>().is_some_and(transient) => Ok(None),
                Err(e) => Err(e),
            },
            |p| children(p, &map),
        )?;
        row["fd"] = json!(fd);
        Ok(row)
    }
    fn observe(
        &mut self,
        read: impl Fn(u32) -> Result<Option<Value>>,
        children: impl Fn(u32) -> Result<Vec<u32>>,
    ) -> Result<Value> {
        let mut row = read(self.pid)?.ok_or("unexpected application exit")?;
        if number(&row, "birth")? != self.birth || row["state"] == "Z" {
            return Err("session ended or restarted".into());
        }
        self.peak_rss = self.peak_rss.max(number(&row, "rss_bytes")?);
        self.peak_anon = self.peak_anon.max(number(&row, "anon_bytes")?);
        let direct = children(self.pid)?;
        let mut pending = direct
            .iter()
            .map(|p| (*p, None))
            .chain(self.seen.iter().map(|(p, b)| (*p, Some(*b))))
            .collect::<Vec<_>>();
        let mut live = BTreeMap::new();
        while let Some((pid, birth)) = pending.pop() {
            let Some(child) = read(pid)? else { continue };
            let key = (pid, number(&child, "birth")?);
            if birth.is_some_and(|b| b != key.1) || live.contains_key(&key) {
                continue;
            }
            live.insert(key, child);
            pending.extend(children(pid)?.into_iter().map(|p| (p, None)));
        }
        self.seen = live.keys().copied().collect();
        let total = |field: &str, all: bool| {
            live.iter()
                .filter(|((pid, _), _)| all || direct.contains(pid))
                .map(|(_, r)| r[field].as_u64())
                .sum::<Option<u64>>()
        };
        row["elapsed_seconds"] = json!(self.start.elapsed().as_millis() as f64 / 1000.);
        row["children"] = json!(live.keys().filter(|(p, _)| direct.contains(p)).count());
        row["descendants"] = json!(live.len());
        row["unreaped_children"] = json!(live.values().filter(|r| r["state"] == "Z").count());
        row["peak_sampled_rss_bytes"] = json!(self.peak_rss);
        row["peak_sampled_anon_bytes"] = json!(self.peak_anon);
        for field in ["rss_bytes", "anon_bytes"] {
            row[format!("direct_child_{field}")] = json!(total(field, false));
            row[format!("child_tree_{field}")] = json!(total(field, true));
        }
        Ok(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Owned;
    use std::process::Command;

    #[test]
    fn only_the_session_root_needs_a_file_descriptor_count() -> Result {
        let pid = std::process::id();
        let mut observer = Session::new(pid)?;
        let process = load(pid, observer.ticks)?;
        assert!(process["rss_bytes"].is_u64());
        assert!(process.get("fd").is_none());
        assert!(observer.sample()?["fd"].is_u64());
        Ok(())
    }

    #[test]
    fn a_zombie_is_counted_and_an_unknown_rss_is_not_zero() -> Result {
        let mut observer = Session::new(std::process::id())?;
        let mut child = Owned::spawn(&mut Command::new("true"))?;
        crate::environment::until("zombie", std::time::Duration::from_secs(15), || {
            Ok(observer.sample()?["unreaped_children"]
                .as_u64()
                .is_some_and(|n| n > 0))
        })?;
        let state = observer.sample()?;
        assert_eq!(state["direct_child_anon_bytes"], Value::Null);
        child.close(std::time::Duration::from_secs(2))?;
        observer.sample()?;
        assert!(observer.seen.iter().all(|(p, _)| *p != child.pid()));
        Ok(())
    }
    #[test]
    fn recycled_pid_does_not_inherit_ownership_or_hide_a_peak() -> Result {
        let row = |id: u32, birth: u64, rss: u64| json!({"pid":id,"state":"S","birth":birth,"rss_bytes":rss,"anon_bytes":rss/2});
        let mut s = Session::new(std::process::id())?;
        s.pid = 1;
        s.birth = 1;
        let mut table = BTreeMap::from([
            (1, row(1, 1, 100)),
            (2, row(2, 1, 200)),
            (3, row(3, 1, 300)),
        ]);
        let first = s.observe(
            |p| Ok(table.get(&p).cloned()),
            |p| {
                Ok(match p {
                    1 => vec![2],
                    2 => vec![3],
                    _ => vec![],
                })
            },
        )?;
        assert_eq!(first["direct_child_rss_bytes"], 200);
        assert_eq!(first["direct_child_anon_bytes"], 100);
        assert_eq!(first["child_tree_rss_bytes"], 500);
        table.insert(2, row(2, 2, 250));
        table.insert(1, row(1, 1, 90));
        table.get_mut(&1).ok_or("fixture")?["anon_bytes"] = json!(70);
        let second = s.observe(|p| Ok(table.get(&p).cloned()), |_| Ok(vec![]))?;
        assert_eq!(second["descendants"], 1);
        assert_eq!(second["direct_child_rss_bytes"], 0);
        assert_eq!(second["child_tree_anon_bytes"], 150);
        assert_eq!(second["peak_sampled_rss_bytes"], 100);
        assert_eq!(second["peak_sampled_anon_bytes"], 70);
        table.insert(1, row(1, 2, 90));
        assert!(
            s.observe(|p| Ok(table.get(&p).cloned()), |_| Ok(vec![]))
                .is_err()
        );
        Ok(())
    }
}
