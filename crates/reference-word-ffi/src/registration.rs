//! No caller-supplied registry keys or DLL destinations. The developer CLI
//! and the managed installation deliberately use different ownership checks.
#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[cfg(all(windows, target_arch = "x86_64"))]
pub use self::registry::{binding, collect, install, run, status, uninstall};

const DLL: &str = "scrinium_word.dll";

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.chars().any(char::is_control)
}

fn digest_folder(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut folder = String::from("sha256-");
    for byte in bytes {
        folder.push(HEX[usize::from(byte >> 4)] as char);
        folder.push(HEX[usize::from(byte & 15)] as char);
    }
    folder
}

fn version(root: &Path, bytes: &[u8]) -> PathBuf {
    root.join(digest_folder(&Sha256::digest(bytes))).join(DLL)
}

fn owned(root: &Path, path: &Path) -> bool {
    let Some(folder) = path.parent() else {
        return false;
    };
    folder.parent() == Some(root)
        && path.file_name().is_some_and(|name| name == DLL)
        && folder
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("sha256-"))
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn ordinary(path: &Path, directory: bool) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT also covers directory junctions.
        if meta.file_attributes() & 0x0400 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let expected = if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    };
    if !expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn matches_file(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    ordinary(path, false)?;
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() != bytes.len() as u64 {
        return Ok(false);
    }
    let mut chunk = [0; 16384];
    for expected in bytes.chunks(chunk.len()) {
        let data = &mut chunk[..expected.len()];
        file.read_exact(data)?;
        if data != expected {
            return Ok(false);
        }
    }
    Ok(true)
}

fn stage(root: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    if bytes.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let path = version(root, bytes);
    let folder = path.parent().ok_or(io::ErrorKind::InvalidData)?;
    ordinary(root, true)?;
    match fs::create_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        result => result?,
    }
    ordinary(folder, true)?;
    if path.try_exists()? && matches_file(&path, bytes)? {
        return Ok(path);
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        // Never allow Word to observe an incomplete replacement.
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    match options.create_new(true).write(true).open(&path) {
        Ok(mut file) => {
            if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                drop(file);
                // Only this call's incomplete file can be discarded.
                let _ = fs::remove_file(&path);
                return Err(e);
            }
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && matches_file(&path, bytes)? => {}
        Err(e) => return Err(e),
    }
    Ok(path)
}

const RETIRED: &str = ".scrinium-retired-";
const MARKER: &[u8] = b"Scrinium.Managed.Word.1\n";

// Called only for the previous, verified binding after a successful commit.
// A marker holds no paths, user data or commands. Never replace an existing file.
fn retire(root: &Path, dll: &Path) -> io::Result<()> {
    ordinary(root, true)?;
    if !owned(root, dll) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let folder = dll
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?;
    fs::File::create_new(root.join(format!("{RETIRED}{folder}")))?.write_all(MARKER)
}

// Scan only marker names at the installation root. Never sweep DLL folders.
fn reap(root: &Path, active: Option<&Path>) -> io::Result<()> {
    ordinary(root, true)?;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(folder) = name.to_str().and_then(|s| s.strip_prefix(RETIRED)) else {
            continue;
        };
        let path = root.join(folder).join(DLL);
        if !owned(root, &path)
            || active.is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(&path))
            || !matches!(matches_file(&entry.path(), MARKER), Ok(true))
        {
            continue;
        }
        match cleanup(root, &path) {
            // Keep the marker on sharing violations or unsafe paths. A changed
            // DLL, on the other hand, is no longer ours and is never retried.
            Err(e) if e.kind() != io::ErrorKind::NotFound => continue,
            _ => fs::remove_file(entry.path())?,
        }
    }
    Ok(())
}

fn cleanup(root: &Path, path: &Path) -> io::Result<()> {
    if !owned(root, path) {
        return Ok(());
    }
    let folder = path.parent().ok_or(io::ErrorKind::InvalidData)?;
    ordinary(root, true)?;
    ordinary(folder, true)?;
    ordinary(path, false)?;
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        // Retain the old version if any process still has it open.
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let mut file = options.read(true).open(path)?;
    let mut hash = Sha256::new();
    let mut data = [0; 16384];
    loop {
        let n = file.read(&mut data)?;
        if n == 0 {
            break;
        }
        hash.update(&data[..n]);
    }
    drop(file);
    if folder == root.join(digest_folder(&hash.finalize())) {
        fs::remove_file(path)?;
        // Nonempty folders belong to the user and must remain intact.
        let _ = fs::remove_dir(folder);
    }
    Ok(())
}

const CLSID: &str = "{9C0E254A-1DC3-4F77-93CE-F73B1BB0765D}";
const PROGID: &str = "Scrinium.Word.Probe";
const FRIENDLY_NAME: &str = "Scrinium Word Probe";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Register,
    Unregister,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> io::Result<Action> {
    let mut args = args.into_iter();
    match (args.next().as_deref().and_then(|s| s.to_str()), args.next()) {
        (Some("register"), None) => Ok(Action::Register),
        (Some("unregister"), None) => Ok(Action::Unregister),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Usage: word-registration register|unregister",
        )),
    }
}

#[derive(PartialEq)]
enum Value<'a> {
    Text(&'a str),
    Dword(u32),
}

struct Key<'a> {
    path: String,
    values: Vec<(&'static str, Value<'a>)>,
}

// Parents come first. Unregistration walks this list in reverse.
fn manifest(dll: &str) -> [Key<'_>; 6] {
    use self::Value::{Dword, Text};
    let class = format!(r"Software\Classes\CLSID\{CLSID}");
    let prog = format!(r"Software\Classes\{PROGID}");
    [
        Key {
            path: class.clone(),
            values: vec![("", Text(FRIENDLY_NAME))],
        },
        Key {
            path: format!(r"{class}\InprocServer32"),
            values: vec![("", Text(dll)), ("ThreadingModel", Text("Apartment"))],
        },
        Key {
            path: format!(r"{class}\ProgID"),
            values: vec![("", Text(PROGID))],
        },
        Key {
            path: prog.clone(),
            values: vec![("", Text(FRIENDLY_NAME))],
        },
        Key {
            path: format!(r"{prog}\CLSID"),
            values: vec![("", Text(CLSID))],
        },
        Key {
            path: format!(r"Software\Microsoft\Office\Word\Addins\{PROGID}"),
            values: vec![
                ("FriendlyName", Text(FRIENDLY_NAME)),
                ("Description", Text("Scrinium Word COM diagnostic")),
                ("LoadBehavior", Dword(0)),
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_one_explicit_action_without_a_custom_path() {
        assert_eq!(
            parse([OsString::from("register")]).ok(),
            Some(Action::Register)
        );
        assert_eq!(
            parse([OsString::from("unregister")]).ok(),
            Some(Action::Unregister)
        );
        assert!(parse([]).is_err());
        assert!(parse([OsString::from("install")]).is_err());
        assert!(parse([OsString::from("register"), OsString::from("other.dll")]).is_err());
    }

    #[test]
    fn keys_belong_to_the_probe_and_enable_only_manual_loading() {
        let dll = r"C:\build\scrinium_word.dll";
        let entries = manifest(dll);
        assert_eq!(entries.len(), 6);
        assert!(
            entries
                .iter()
                .all(|key| key.path.contains(CLSID) || key.path.contains(PROGID))
        );
        let path = format!(r"Software\Classes\CLSID\{CLSID}\InprocServer32");
        assert!(entries.iter().any(|key| {
            key.path == path
                && key.values.contains(&("", Value::Text(dll)))
                && key
                    .values
                    .contains(&("ThreadingModel", Value::Text("Apartment")))
        }));
        assert!(entries.iter().any(|key| key.path
            == format!(r"Software\Microsoft\Office\Word\Addins\{PROGID}")
            && key.values.contains(&("LoadBehavior", Value::Dword(0)))));
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod registry {
    use super::*;
    use std::{
        env,
        path::{Component, Prefix},
    };
    use winreg::{
        HKCU, HKLM, RegValue,
        enums::{KEY_SET_VALUE, REG_CREATED_NEW_KEY},
        transaction::Transaction,
        types::ToRegValue,
    };

    impl Value<'_> {
        fn raw(&self) -> RegValue<'_> {
            match self {
                Self::Text(value) => value.to_reg_value(),
                Self::Dword(value) => value.to_reg_value(),
            }
        }
    }

    fn conflict(path: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("Conflicting registration: {path}"),
        )
    }

    fn register(keys: &[Key<'_>], tx: &Transaction) -> io::Result<()> {
        for entry in keys {
            let (key, disposition) =
                HKCU.create_subkey_transacted_with_flags(&entry.path, tx, KEY_SET_VALUE)?;
            if disposition != REG_CREATED_NEW_KEY {
                return Err(conflict(&entry.path));
            }
            for (name, value) in &entry.values {
                key.set_raw_value(name, &value.raw())?;
            }
        }
        Ok(())
    }

    fn verify(keys: &[Key<'_>], tx: &Transaction) -> io::Result<()> {
        for entry in keys {
            let key = HKCU.open_subkey_transacted(&entry.path, tx)?;
            let info = key.query_info()?;
            let children = keys
                .iter()
                .filter(|child| Path::new(&child.path).parent() == Some(Path::new(&entry.path)))
                .count();
            if info.values as usize != entry.values.len() || info.sub_keys as usize != children {
                return Err(conflict(&entry.path));
            }
            for (name, value) in &entry.values {
                let actual = key.get_raw_value(name)?;
                // Word can change this DWORD when the developer toggles
                // the add-in. Other values, including DLL path, must match.
                let toggled = *name == "LoadBehavior"
                    && [1_u32, 2, 3, 8, 9, 16]
                        .iter()
                        .any(|n| n.to_reg_value() == actual);
                if !toggled && actual != value.raw() {
                    return Err(conflict(&entry.path));
                }
            }
        }
        Ok(())
    }

    fn unregister(keys: &[Key<'_>], tx: &Transaction) -> io::Result<()> {
        verify(keys, tx)?;
        for entry in keys.iter().rev() {
            // Nonrecursive deletion also rejects unexpected subkeys.
            HKCU.delete_subkey_transacted(&entry.path, tx)?;
        }
        Ok(())
    }

    fn no_machine_install(keys: &[Key<'_>]) -> io::Result<()> {
        for entry in keys {
            match HKLM.open_subkey(&entry.path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
                Ok(_) => return Err(conflict(&entry.path)),
            }
        }
        Ok(())
    }

    struct Installed {
        dll: PathBuf,
        exe: PathBuf,
        db: PathBuf,
        library: String,
    }

    fn local(path: &Path) -> io::Result<&str> {
        let drive = matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
        if !drive || !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        path.to_str()
            .filter(|s| !s.contains('\0'))
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }

    const OWNER: &str = "Scrinium.Managed.Word.1";
    impl Installed {
        fn keys(&self) -> io::Result<[Key<'_>; 6]> {
            if !valid_id(&self.library)
                || !self
                    .exe
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let mut keys = manifest(local(&self.dll)?);
            keys[0].values.extend([
                ("ScriniumOwner", Value::Text(OWNER)),
                ("ScriniumExe", Value::Text(local(&self.exe)?)),
                ("ScriniumDatabase", Value::Text(local(&self.db)?)),
                ("ScriniumLibraryId", Value::Text(&self.library)),
            ]);
            Ok(keys)
        }
    }

    fn current(tx: &Transaction) -> io::Result<Option<Installed>> {
        let paths = manifest("");
        let class = match HKCU.open_subkey_transacted(&paths[0].path, tx) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if !matches!(
            class.get_value::<String, _>("ScriniumOwner").as_deref(),
            Ok(OWNER)
        ) {
            return Err(conflict(&paths[0].path));
        }
        let inproc = HKCU.open_subkey_transacted(&paths[1].path, tx)?;
        let record = Installed {
            dll: inproc.get_value::<String, _>("")?.into(),
            exe: class.get_value::<String, _>("ScriniumExe")?.into(),
            db: class.get_value::<String, _>("ScriniumDatabase")?.into(),
            library: class.get_value("ScriniumLibraryId")?,
        };
        verify(&record.keys()?, tx)?;
        Ok(Some(record))
    }

    // Only the class binding and the InprocServer32 path change. Do not
    // reset Word's LoadBehavior when updating a user-enabled installation.
    fn replace(next: &[Key<'_>; 6], tx: &Transaction) -> io::Result<()> {
        for entry in &next[..2] {
            let key = HKCU.open_subkey_transacted_with_flags(&entry.path, tx, KEY_SET_VALUE)?;
            for (name, value) in &entry.values {
                key.set_raw_value(name, &value.raw())?;
            }
        }
        Ok(())
    }

    fn exclusive(root: &Path) -> io::Result<fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        ordinary(root, true)?;
        // FILE_FLAG_DELETE_ON_CLOSE. A preexisting file is never opened.
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(0x0400_0000)
            .open(root.join(".scrinium-word-install.lock"))
    }

    /// Stage the versioned DLL, then atomically publish the binding and
    /// per-user COM registration. An initial install never enables autoload.
    pub fn install(
        root: &Path,
        dll: &[u8],
        exe: &Path,
        db: &Path,
        library: &str,
    ) -> io::Result<()> {
        let next = Installed {
            dll: version(root, dll),
            exe: exe.into(),
            db: db.into(),
            library: library.into(),
        };
        let keys = next.keys()?;
        ordinary(exe, false)?;
        ordinary(db, false)?;
        no_machine_install(&keys)?;
        fs::create_dir_all(root)?;
        let _guard = exclusive(root)?;
        let tx = Transaction::new()?;
        let old = current(&tx)?;
        if let Some(previous) = &old {
            if !owned(root, &previous.dll) {
                return Err(conflict(&keys[0].path));
            }
            replace(&keys, &tx)?;
        } else {
            register(&keys, &tx)?;
        }
        // Registry writes stay invisible until the complete file is ready.
        let path = stage(root, dll)?;
        tx.commit()?;
        // Housekeeping cannot invalidate a committed registration.
        if let Some(previous) = old.filter(|p| p.dll != path) {
            let _ = retire(root, &previous.dll);
        }
        let _ = reap(root, Some(&path));
        Ok(())
    }

    /// Remove only a verified managed registration for this installation root.
    pub fn uninstall(root: &Path) -> io::Result<()> {
        local(root)?;
        let _guard = exclusive(root)?;
        let tx = Transaction::new()?;
        let Some(previous) = current(&tx)? else {
            return reap(root, None);
        };
        if !owned(root, &previous.dll) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        unregister(&previous.keys()?, &tx)?;
        tx.commit()?;
        // A loaded DLL stays queued after its registration is gone.
        let _ = retire(root, &previous.dll);
        let _ = reap(root, None);
        Ok(())
    }

    /// Retry previously retired versions after Word exits, without changing
    /// the registration or deleting any DLL that is still active.
    pub fn collect(root: &Path) -> io::Result<()> {
        local(root)?;
        let _guard = match exclusive(root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        no_machine_install(&manifest(""))?;
        let tx = Transaction::new()?;
        let active = current(&tx)?;
        if active
            .as_ref()
            .is_some_and(|entry| !owned(root, &entry.dll))
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        reap(root, active.as_ref().map(|entry| entry.dll.as_path()))
    }

    /// Check the current per-user binding and compare the DLL byte for byte.
    pub fn status(root: &Path, dll: &[u8], exe: &Path, db: &Path) -> io::Result<bool> {
        let tx = Transaction::new()?;
        let record = match current(&tx) {
            Ok(Some(record)) => record,
            Ok(None) => return Ok(false),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::AlreadyExists
                ) =>
            {
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        if record.exe != exe || record.db != db || record.dll != version(root, dll) {
            return Ok(false);
        }
        let folder = record.dll.parent().ok_or(io::ErrorKind::InvalidData)?;
        match ordinary(root, true)
            .and_then(|()| ordinary(folder, true))
            .and_then(|()| matches_file(&record.dll, dll))
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            result => result,
        }
    }

    /// Resolve the picker executable, database and library identifier together.
    pub fn binding() -> io::Result<(PathBuf, PathBuf, String)> {
        let tx = Transaction::new()?;
        let record = current(&tx)?.ok_or(io::ErrorKind::NotFound)?;
        Ok((record.exe, record.db, record.library))
    }

    /// Updates only this build's per-user Word registration, atomically.
    pub fn run() -> io::Result<()> {
        let action = parse(env::args_os().skip(1))?;
        let dll = env::current_exe()?.with_file_name("scrinium_word.dll");
        if !matches!(dll.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err(io::Error::other("A local drive path is required."));
        }
        let keys = manifest(
            dll.to_str()
                .ok_or_else(|| io::Error::other("Invalid Unicode DLL path."))?,
        );
        if action == Action::Register {
            if !dll.symlink_metadata()?.is_file() {
                return Err(io::Error::other(
                    "Expected scrinium_word.dll beside this executable.",
                ));
            }
            // Never shadow a system installation or write to HKLM.
            no_machine_install(&keys)?;
        }
        // Returning before commit drops the transaction and rolls back
        // all changes, including any previously processed keys.
        let tx = Transaction::new()?;
        match action {
            Action::Register => register(&keys, &tx)?,
            Action::Unregister => unregister(&keys, &tx)?,
        }
        tx.commit()
    }

    #[test]
    fn managed_update_preserves_word_preferences_and_rejects_manual_claims() -> io::Result<()> {
        let tx = Transaction::new()?;
        let instance = |dll: &str| Installed {
            dll: PathBuf::from(dll),
            exe: PathBuf::from(r"C:\test\Scrinium.exe"),
            db: PathBuf::from(r"C:\test\library.sqlite"),
            library: "library-1".into(),
        };
        let old = instance(r"C:\test\old\scrinium_word.dll");
        let new = instance(r"C:\test\new\scrinium_word.dll");
        let (mut keys, mut next, mut manual) = (old.keys()?, new.keys()?, manifest(""));
        let sandbox = format!(r"Software\ScriniumManagedTest-{}", std::process::id());
        for entries in [&mut keys, &mut next, &mut manual] {
            rebase(entries, &sandbox);
        }
        register(&keys, &tx)?;
        assert!(verify(&manual, &tx).is_err());
        let office = HKCU.open_subkey_transacted_with_flags(&keys[5].path, &tx, KEY_SET_VALUE)?;
        office.set_value("LoadBehavior", &1u32)?;
        drop(office);
        verify(&keys, &tx)?;
        replace(&next, &tx)?;
        assert!(verify(&keys, &tx).is_err());
        verify(&next, &tx)?;
        let office = HKCU.open_subkey_transacted(&keys[5].path, &tx)?;
        assert_eq!(office.get_value::<u32, _>("LoadBehavior")?, 1);
        drop(office);
        unregister(&next, &tx)?;
        tx.rollback()
    }

    #[cfg(test)]
    fn rebase(keys: &mut [Key<'_>], sandbox: &str) {
        for (i, key) in keys.iter_mut().enumerate() {
            key.path = if i == 0 {
                sandbox.into()
            } else {
                format!(r"{sandbox}\{i}")
            };
        }
    }

    #[test]
    fn register_refuse_conflicts_and_remove_only_known_values() -> io::Result<()> {
        let mut keys = manifest(r"C:\test\scrinium_word.dll");
        let sandbox = format!(r"Software\ScriniumWordProbeTest-{}", std::process::id());
        rebase(&mut keys, &sandbox);
        // No actual Office or COM registration paths. Never commit.
        let tx = Transaction::new()?;
        register(&keys, &tx)?;
        assert!(register(&keys, &tx).is_err());
        let word = HKCU.open_subkey_transacted_with_flags(
            &keys[5].path,
            &tx,
            winreg::enums::KEY_SET_VALUE,
        )?;
        word.set_value("Foreign", &1_u32)?;
        assert!(unregister(&keys, &tx).is_err());
        word.delete_value("Foreign")?;
        word.set_value("LoadBehavior", &17_u32)?;
        assert!(unregister(&keys, &tx).is_err());
        word.set_value("LoadBehavior", &1_u32)?;
        drop(word);
        unregister(&keys, &tx)?;
        assert!(HKCU.open_subkey_transacted(&sandbox, &tx).is_err());
        tx.rollback()
    }
}
#[cfg(test)]
mod deployment_tests {
    use super::*;

    #[test]
    fn collect_retries_only_explicitly_retired_inactive_versions() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("scrinium-retired-{}", std::process::id()));
        fs::create_dir(&root)?;
        let old = stage(&root, b"old")?;
        let current = stage(&root, b"active")?;
        let other = stage(&root, b"unmarked")?;
        let changed = stage(&root, b"changed")?;
        for dll in [&old, &current, &changed] {
            retire(&root, dll)?;
        }
        fs::write(&changed, b"replaced")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let held = fs::OpenOptions::new().read(true).share_mode(0).open(&old)?;
            reap(&root, Some(&current))?;
            drop(held);
            assert!(old.exists());
        }
        reap(&root, Some(&current))?;
        assert!(!old.exists());
        assert!(current.exists());
        assert!(other.exists());
        assert_eq!(fs::read(&changed)?, b"replaced");
        #[cfg(unix)]
        {
            // Even a matching file reached through a redirected folder is
            // outside the managed version and must never be removed.
            let link = version(&root, b"target");
            let slot = link.parent().ok_or(io::ErrorKind::InvalidData)?;
            let outside = root.join("unmanaged");
            fs::create_dir(&outside)?;
            fs::write(outside.join(DLL), b"target")?;
            std::os::unix::fs::symlink(&outside, slot)?;
            retire(&root, &link)?;
            reap(&root, Some(&current))?;
            assert_eq!(fs::read(outside.join(DLL))?, b"target");
            fs::remove_file(slot)?;
            fs::remove_file(outside.join(DLL))?;
            fs::remove_dir(outside)?;
        }
        reap(&root, None)?;
        assert!(!current.exists());
        assert!(other.exists());
        cleanup(&root, &other)?;
        fs::remove_file(&changed)?;
        fs::remove_dir(changed.parent().ok_or(io::ErrorKind::InvalidData)?)?;
        fs::remove_dir(root)
    }

    #[test]
    fn versions_coexist_and_cleanup_never_removes_unrelated_files() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("scrinium-word-test-{}", std::process::id()));
        fs::create_dir(&root)?;
        let first = stage(&root, b"one")?;
        let second = stage(&root, b"two")?;
        assert_ne!(first, second);
        assert_eq!(first, stage(&root, b"one")?);
        assert!(matches_file(&first, b"one")?);
        assert!(!matches_file(&first, b"other")?);
        let extra = first.with_file_name("notes");
        fs::write(&extra, b"keep")?;
        cleanup(&root, &first)?;
        assert!(!first.exists());
        assert_eq!(fs::read(&extra)?, b"keep");
        assert!(second.exists());
        fs::write(&second, b"tampered")?;
        assert!(stage(&root, b"two").is_err());
        cleanup(&root, &second)?;
        assert_eq!(fs::read(&second)?, b"tampered");
        fs::remove_file(&extra)?;
        fs::remove_file(&second)?;
        fs::remove_dir(first.parent().ok_or(io::ErrorKind::InvalidData)?)?;
        fs::remove_dir(second.parent().ok_or(io::ErrorKind::InvalidData)?)?;
        fs::remove_dir(root)
    }

    #[test]
    fn owner_path_and_binding_validation_reject_injected_values() {
        let root = std::env::temp_dir();
        assert!(owned(&root, &version(&root, b"x")));
        assert!(!owned(&root, &root.join("scrinium_word.dll")));
        assert!(!owned(&root, &root.join("../outside/scrinium_word.dll")));
        assert!(!owned(&root, &root.join("unrelated/scrinium_word.dll")));
        assert!(!valid_id(""));
        assert!(!valid_id("foo\0bar"));
        assert!(valid_id("library-1"));
    }
}
