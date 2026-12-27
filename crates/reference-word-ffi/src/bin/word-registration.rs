//! Developer-only opt-in registration of the sibling Word probe DLL.
#![forbid(unsafe_code)]

#[cfg(all(windows, target_arch = "x86_64"))]
fn main() -> std::io::Result<()> {
    registration::registry::run()
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn main() -> std::io::Result<()> {
    Err(std::io::Error::other(
        "Requires Windows x64 and 64-bit Word.",
    ))
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod registration {
    use std::{ffi::OsString, io};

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
    pub(super) mod registry {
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

        fn unregister(keys: &[Key<'_>], tx: &Transaction) -> io::Result<()> {
            for entry in keys.iter().rev() {
                let key = HKCU.open_subkey_transacted(&entry.path, tx)?;
                if key.query_info()?.values as usize != entry.values.len() {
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
                drop(key);
                // Nonrecursive deletion also rejects unexpected subkeys.
                HKCU.delete_subkey_transacted(&entry.path, tx)?;
            }
            Ok(())
        }

        /// Updates only this build's per-user Word registration, atomically.
        pub(crate) fn run() -> io::Result<()> {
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
                for entry in &keys {
                    match HKLM.open_subkey(&entry.path) {
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e),
                        Ok(_) => return Err(conflict(&entry.path)),
                    }
                }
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
        fn register_refuse_conflicts_and_remove_only_known_values() -> io::Result<()> {
            let mut keys = manifest(r"C:\test\scrinium_word.dll");
            let sandbox = format!(r"Software\ScriniumWordProbeTest-{}", std::process::id());
            for (i, key) in keys.iter_mut().enumerate() {
                key.path = if i == 0 {
                    sandbox.clone()
                } else {
                    format!(r"{sandbox}\{i}")
                };
            }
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
}
