//! Process ownership common to the PDF, page layout and inference adapters.
use std::{
    io,
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

/// Choose a trusted binary at the composition root. The default host must
/// handle the worker flags before launching any user interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerProgram(Program);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Program {
    #[default]
    Host,
    Trusted(PathBuf),
    Unavailable,
}

impl WorkerProgram {
    /// Use an explicitly trusted worker for a host without worker entry points.
    /// Never derive this path from a document, library or model profile.
    pub fn from_path(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        if !path.is_absolute() || !path.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self(Program::Trusted(path)))
    }

    /// For hosts without a worker. Never fall back to launching the current process.
    pub fn unavailable() -> Self {
        Self(Program::Unavailable)
    }

    pub(super) fn command(&self) -> io::Result<Command> {
        match &self.0 {
            Program::Trusted(path) => Ok(Command::new(path)),
            Program::Host => Ok(Command::new(std::env::current_exe()?)),
            Program::Unavailable => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "No worker program configured",
            )),
        }
    }
}

// Keep responsibility for cleanup even if connecting a pipe or starting
// a reader thread fails, or a cancelled operation loses a race with spawn.
pub(super) struct Managed(pub(super) Child);

impl Drop for Managed {
    fn drop(&mut self) {
        // A child might have exited already. Always attempt to reap it.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn spawn(mut command: Command) -> io::Result<(Managed, ChildStdin, ChildStdout)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = Managed(
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let input = child.0.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let output = child.0.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    Ok((child, input, output))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_trusted_absolute_program_can_replace_the_host() -> io::Result<()> {
        assert!(matches!(
            WorkerProgram::unavailable().command(),
            Err(e) if e.kind() == io::ErrorKind::Unsupported
        ));
        assert!(WorkerProgram::from_path("worker").is_err());
        let root = tempfile::tempdir()?;
        assert!(WorkerProgram::from_path(root.path()).is_err());
        let native = root.path().join("worker");
        assert!(WorkerProgram::from_path(&native).is_err());
        std::fs::write(&native, b"never executed")?;
        let program = WorkerProgram::from_path(&native)?;
        assert_eq!(program.command()?.get_program(), native);
        assert_eq!(
            WorkerProgram::default().command()?.get_program(),
            std::env::current_exe()?
        );
        Ok(())
    }
}
