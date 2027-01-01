//! Install a private executable for each test. No runtime crate depends on the E2E crate.
use serde_json::Value;
use std::{
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

fn artifact(stdout: &[u8]) -> io::Result<PathBuf> {
    let mut found = None;
    for line in stdout
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
    {
        let data: Value = serde_json::from_slice(line)?;
        if data["reason"] == "compiler-artifact"
            && data["target"]["name"] == "fixture-worker"
            && let Some(path) = data["executable"].as_str()
        {
            if found.is_some() {
                return Err(io::Error::other("Duplicate fixture executable"));
            }
            found = Some(PathBuf::from(path));
        }
    }
    found.ok_or_else(|| io::Error::other("Cargo did not emit a fixture worker executable"))
}

fn locate() -> io::Result<PathBuf> {
    let path = if let Some(path) = env::var_os("SCRINIUM_TEST_WORKER") {
        PathBuf::from(path)
    } else {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let output = Command::new(env!("CARGO"))
            .current_dir(workspace)
            .args([
                "build",
                "--locked",
                "-p",
                "scrinium-e2e",
                "--bin",
                "fixture-worker",
                "--message-format",
                "json",
            ])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "Build fixture-worker: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        artifact(&output.stdout)?
    };
    if !path.is_file() {
        return Err(io::Error::other(format!("No worker at {}", path.display())));
    }
    path.canonicalize()
}

/// Copy the selected binary beside its per-case input and release markers.
pub fn install(root: &Path) -> io::Result<PathBuf> {
    static PROGRAM: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let source = PROGRAM
        .get_or_init(|| locate().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| io::Error::other(e.clone()))?;
    let target = root.join("worker");
    let mut file = fs::File::create_new(&target)?;
    io::copy(&mut fs::File::open(source)?, &mut file)?;
    file.set_permissions(fs::Permissions::from_mode(0o700))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_named_binary_from_cargo_json() -> Result<(), Box<dyn std::error::Error>> {
        let executable = Path::new("/temporary path/fixture-worker");
        let lines=br#"{"reason":"compiler-artifact","target":{"name":"other"},"executable":"/other"}
{"reason":"compiler-artifact","target":{"name":"fixture-worker"},"executable":"/temporary path/fixture-worker"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(artifact(lines)?, executable);
        assert!(artifact(br#"{"reason":"compiler-artifact","target":{"name":"fixture-worker"},"executable":null}"#).is_err());
        assert!(artifact(br#"{"reason":"compiler-artifact","target":{"name":"other"},"executable":"/other"}"#).is_err());
        Ok(())
    }
}
