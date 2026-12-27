//! One local, single-instance pipe per request. Both ends use synchronous
//! nonblocking handles. No detached operation can outlive a Rust buffer.

use crate::pipe_frame as frame;
use std::{
    fs::File,
    io::{self, ErrorKind},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Component, Path, Prefix},
    process::{self, Child, Command, Stdio},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::Win32::System::Com::CoCreateGuid;
use windows_core::PCWSTR;
use windows_sys::Win32::{
    Foundation::{
        ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, GENERIC_READ, GENERIC_WRITE,
        INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
        SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
            GetNamedPipeServerProcessId, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PeekNamedPipe,
            SetNamedPipeHandleState,
        },
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};

/// Start the specified local picker and exchange one length-prefixed request
/// and reply. Call this on a worker with an explicit absolute executable path.
pub fn exchange(exe: &Path, request: &[u8], timeout: Duration) -> io::Result<Vec<u8>> {
    let local = matches!(exe.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    if !local
        || !exe.is_absolute()
        || !exe
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || !exe.symlink_metadata()?.is_file()
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    serve(request, timeout, |name| {
        Command::new(exe)
            .args(["--word-pick", name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    })
}

fn serve(
    request: &[u8],
    timeout: Duration,
    spawn: impl FnOnce(&str) -> io::Result<Child>,
) -> io::Result<Vec<u8>> {
    frame::validate(request)?;
    let until = frame::deadline(timeout)?;
    let (name, mut server) = listen()?;
    let mut child = spawn(&name)?;
    accept(&server, child.id(), until)?;
    if child.try_wait()?.is_some() {
        return Err(ErrorKind::BrokenPipe.into());
    }
    frame::send(&mut server, request, until)?;
    frame::read(&mut PipeReader(&mut server), until)
}

/// One-use response channel tied to the authenticated Word process.
pub struct Reply {
    pipe: File,
    _word: OwnedHandle,
    until: Instant,
}

impl Reply {
    /// Reply within the original receive deadline. Drop to cancel.
    pub fn send(mut self, bytes: &[u8]) -> io::Result<()> {
        frame::send(&mut self.pipe, bytes, self.until)
    }
}

/// Accept a single request from the registered Word installation of the
/// current user. The deadline includes time spent choosing references.
pub fn receive(endpoint: &str, timeout: Duration) -> io::Result<(Vec<u8>, Reply)> {
    frame::server_pid(endpoint)?;
    let key = winreg::HKLM
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\WINWORD.EXE")?;
    let registered: String = key.get_value("")?;
    let word = Path::new(registered.trim_matches('"'));
    if !word.is_absolute()
        || !word
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("WINWORD.EXE"))
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    connect(endpoint, timeout, word)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn pipe_name(endpoint: &str) -> Vec<u16> {
    wide(&format!(r"\\.\pipe\Scrinium.Word.{endpoint}"))
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn user(process: Option<&OwnedHandle>) -> io::Result<String> {
    let process = match process {
        Some(process) => process.as_raw_handle(),
        // SAFETY: Current process pseudo-handle is borrowed, never closed.
        None => unsafe { GetCurrentProcess() },
    };
    let mut token = null_mut();
    // SAFETY: The process is live, and the output slot is writable.
    check(unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) })?;
    // SAFETY: OpenProcessToken returned one owned token handle.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    #[repr(C)]
    struct UserBuffer(TOKEN_USER, [u8; SECURITY_MAX_SID_SIZE as usize]);
    let mut info = UserBuffer(TOKEN_USER::default(), [0; SECURITY_MAX_SID_SIZE as usize]);
    let mut used = 0;
    // SAFETY: The aligned buffer has room for TOKEN_USER and its inline SID.
    // Both it and the returned length slot outlive the synchronous call.
    check(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            std::ptr::from_mut(&mut info).cast(),
            size_of::<UserBuffer>() as u32,
            &mut used,
        )
    })?;
    let mut text = null_mut();
    // SAFETY: TokenUser initialized the SID inside the still-live buffer.
    check(unsafe { ConvertSidToStringSidW(info.0.User.Sid, &mut text) })?;
    // SAFETY: The system returned a NUL-terminated string, copied before free.
    let sid = unsafe { PCWSTR(text).to_string() };
    // SAFETY: ConvertSidToStringSidW gives ownership to LocalFree.
    unsafe { LocalFree(text.cast()) };
    sid.map_err(|_| ErrorKind::InvalidData.into())
}

fn listen() -> io::Result<(String, File)> {
    // SAFETY: CoCreateGuid returns an independent GUID and retains no pointers.
    let guid = unsafe { CoCreateGuid() }.map_err(io::Error::other)?;
    let endpoint = frame::endpoint(process::id(), guid.to_u128());
    let path = pipe_name(&endpoint);
    // Protected DACL: grant only the current account, no inherited permissions.
    let sddl = wide(&format!("D:P(A;;GA;;;{})", user(None)?));
    let mut descriptor = null_mut();
    // SAFETY: SDDL is NUL terminated and the descriptor slot is writable.
    check(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    })?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let capacity = frame::MAX as u32 + 4;
    // SAFETY: The local path and DACL remain live during pipe creation.
    // Byte mode and PIPE_NOWAIT are synchronous and do not retain buffers.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            capacity,
            capacity,
            0,
            &attributes,
        )
    };
    let result = if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: A successful creation transferred one owned file handle.
        Ok((endpoint, unsafe { File::from_raw_handle(handle) }))
    };
    // SAFETY: The descriptor was allocated by the SDDL conversion above.
    unsafe { LocalFree(descriptor) };
    result
}

fn accept(server: &File, child_pid: u32, until: Instant) -> io::Result<()> {
    frame::retry(until, || {
        // SAFETY: The server is synchronous and does not use OVERLAPPED.
        let started = unsafe { ConnectNamedPipe(server.as_raw_handle(), null_mut()) };
        if started != 0 {
            // In NOWAIT mode the first call can just enable listening.
            return Err(ErrorKind::WouldBlock.into());
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_PIPE_LISTENING) => Err(ErrorKind::WouldBlock.into()),
            Some(ERROR_PIPE_CONNECTED) => Ok(()),
            _ => Err(error),
        }
    })?;
    let mut pid = 0;
    // SAFETY: The connected pipe and output slot live throughout the call.
    check(unsafe { GetNamedPipeClientProcessId(server.as_raw_handle(), &mut pid) })?;
    if pid != child_pid {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

// std::fs::File may translate a successful zero-byte PIPE_NOWAIT read
// into EOF. Query availability first so an idle peer is not a closed peer.
struct PipeReader<'a>(&'a mut File);

impl io::Read for PipeReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut available = 0;
        // SAFETY: This is a connected, synchronous pipe with one reader.
        // Only the available count is requested and its slot is live.
        check(unsafe {
            PeekNamedPipe(
                self.0.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        })?;
        if available == 0 {
            return Err(ErrorKind::WouldBlock.into());
        }
        let n = buf.len().min(available as usize);
        self.0.read(&mut buf[..n])
    }
}

fn connect(endpoint: &str, timeout: Duration, trusted: &Path) -> io::Result<(Vec<u8>, Reply)> {
    let until = frame::deadline(timeout)?;
    let expected = frame::server_pid(endpoint)?;
    let path = pipe_name(endpoint);
    // SAFETY: The validated name is local and NUL-terminated. The pipe is
    // already listening. Never grant the server client impersonation rights.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateFileW returned one owned synchronous pipe handle.
    let mut pipe = unsafe { File::from_raw_handle(handle) };
    // SAFETY: This synchronous handle remains open. The mode pointer is valid
    // and the unused collection parameters are optional.
    check(unsafe { SetNamedPipeHandleState(handle, &PIPE_NOWAIT, null(), null()) })?;
    let mut pid = 0;
    // SAFETY: The pipe is live and pid is a writable DWORD.
    check(unsafe { GetNamedPipeServerProcessId(handle, &mut pid) })?;
    if pid != expected {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let word = authenticate(pid, trusted)?;
    let bytes = frame::read(&mut PipeReader(&mut pipe), until)?;
    Ok((
        bytes,
        Reply {
            pipe,
            _word: word,
            until,
        },
    ))
}

fn authenticate(pid: u32, trusted: &Path) -> io::Result<OwnedHandle> {
    // SAFETY: Request query access only; never inherit the process handle.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcess returned one owned handle. Retain it through reply.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut image = vec![0_u16; 32768];
    let mut size = image.len() as u32;
    // SAFETY: The image buffer holds the supplied number of UTF-16 units,
    // and the process handle remains live until after this query.
    check(unsafe { QueryFullProcessImageNameW(raw, 0, image.as_mut_ptr(), &mut size) })?;
    let path = String::from_utf16(&image[..size as usize]).map_err(|_| ErrorKind::InvalidData)?;
    if !trusted.as_os_str().eq_ignore_ascii_case(&path) || user(Some(&process))? != user(None)? {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(process)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    const TIMEOUT: Duration = Duration::from_secs(15);

    #[test]
    fn child_process_round_trip() -> io::Result<()> {
        let exe = env::current_exe()?;
        let reply = serve(&vec![0x32; frame::MAX], TIMEOUT, |name| {
            Command::new(exe)
                .args(["--exact", "abi::pipe::tests::child_process_peer"])
                .env("SCRINIUM_WORD_PIPE_TEST", name)
                .spawn()
        })?;
        assert_eq!(reply, b"accepted");
        Ok(())
    }

    #[test]
    fn child_process_peer() -> io::Result<()> {
        let Ok(name) = env::var("SCRINIUM_WORD_PIPE_TEST") else {
            return Ok(());
        };
        let (request, reply) = connect(&name, TIMEOUT, &env::current_exe()?)?;
        assert_eq!(request, vec![0x32; frame::MAX]);
        reply.send(b"accepted")
    }

    #[test]
    fn rejects_same_account_client_with_the_wrong_pid_before_sending() -> io::Result<()> {
        let (name, server) = listen()?;
        let exe = env::current_exe()?;
        let peer = std::thread::spawn(move || connect(&name, TIMEOUT, &exe));
        let wrong_pid = process::id().wrapping_add(1);
        let result = accept(&server, wrong_pid, frame::deadline(TIMEOUT)?);
        drop(server);
        assert!(matches!(result, Err(e) if e.kind() == ErrorKind::PermissionDenied));
        assert!(matches!(peer.join(), Ok(Err(_))));
        Ok(())
    }

    #[test]
    fn rejects_incorrect_peers_and_bounds_the_wait() -> io::Result<()> {
        let (name, server) = listen()?;
        let unauthorized = connect(&name, TIMEOUT, Path::new(r"C:\not-the-host.exe"));
        assert!(matches!(unauthorized, Err(e) if e.kind() == ErrorKind::PermissionDenied));
        drop(server);
        let (_, server) = listen()?;
        let deadline = frame::deadline(Duration::from_millis(50))?;
        assert!(
            matches!(accept(&server, 123, deadline), Err(e) if e.kind() == ErrorKind::TimedOut)
        );
        Ok(())
    }
}
