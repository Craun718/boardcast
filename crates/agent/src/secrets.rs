//! Where the API key and the proxy password are kept: the system keychain (the macOS and iPadOS Keychain, the
//! Windows Credential Manager, the Secret Service of GNOME Keyring or KWallet on Linux), never the
//! settings file.
//!
//! Where there is no keychain, as on a Linux desktop without a Secret Service, they go to `secrets.json`
//! beside the settings, readable by this user only and encrypted with ChaCha20-Poly1305 under a key
//! derived from this machine's id and the user's home folder. That keeps a copy of the file (a backup,
//! a synced folder) unreadable anywhere else; it cannot keep out a program already running as this user
//! on this machine, which is what the keychain is for.
//!
//! A keychain that cannot be asked is never taken for an empty one: what it said is logged (the diagnostic
//! event log) and kept for Settings to show ([`problem`]), a read that failed is tried again on the next
//! [`load`], and an empty value saved before the key could ever be read does not remove it.

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

/// The keychain entry's service, the app's id.
#[cfg_attr(test, allow(dead_code))]
const SERVICE: &str = "app.alcyo.board";
const FILE: &str = "secrets.json";

/// Where a secret ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Keychain,
    /// In the encrypted file, as no keychain was there to take it.
    File,
}

/// A keychain: the system's, or a stand-in in tests. Neither error may hold the secret itself.
pub trait Keychain: Send + Sync {
    /// `Ok(None)` when the keychain works but holds nothing under `name`; `Err` with why it could not be asked.
    fn get(&self, name: &str) -> Result<Option<String>, String>;
    /// Keep `value` under `name`, replacing what is there; an empty value removes it.
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
}

/// The secrets of one settings folder's owner, through one keychain.
pub struct Secrets<K: Keychain> {
    keychain: K,
    /// What was last read or written, so saving the settings again (which happens on every change of any
    /// setting) does not ask the keychain each time. A secret whose read failed is not here, so it is asked again.
    known: Mutex<HashMap<String, (String, Kept)>>,
    /// What the keychain last said when it could not be asked, until it next answers.
    problem: Mutex<Option<String>>,
}

impl<K: Keychain> Secrets<K> {
    pub fn new(keychain: K) -> Self {
        Self { keychain, known: Mutex::new(HashMap::new()), problem: Mutex::new(None) }
    }

    fn known(&self, name: &str) -> Option<(String, Kept)> {
        self.known.lock().ok()?.get(name).cloned()
    }

    fn remember(&self, name: &str, value: &str, kept: Kept) {
        if let Ok(mut known) = self.known.lock() {
            known.insert(name.to_string(), (value.to_string(), kept));
        }
    }

    /// Note what went wrong, in the event log and for Settings. Never with the secret: only its name.
    fn trouble(&self, op: &str, name: &str, error: &str) {
        eprintln!("keychain: could not {op} {name}: {error}");
        alcyo_diag::event("secrets.keychain", json!({ "op": op, "name": name, "error": error }));
        if let Ok(mut problem) = self.problem.lock() {
            *problem = Some(error.to_string());
        }
    }

    fn answered(&self) {
        if let Ok(mut problem) = self.problem.lock() {
            *problem = None;
        }
    }

    /// What the keychain said when it last could not be asked, if it has not answered since.
    pub fn problem(&self) -> Option<String> {
        self.problem.lock().ok()?.clone()
    }

    /// Where the secrets are kept now: in the file if any of them is.
    pub fn kept(&self) -> Kept {
        let file = self.known.lock().ok().map(|k| k.values().any(|(v, kept)| !v.is_empty() && *kept == Kept::File));
        if file == Some(true) {
            Kept::File
        } else {
            Kept::Keychain
        }
    }

    /// The secret saved under `name`, or an empty string when there is none or it cannot be read now.
    pub fn load(&self, dir: &Path, name: &str) -> String {
        if let Some((value, _)) = self.known(name) {
            return value;
        }
        match self.keychain.get(name) {
            Ok(Some(value)) => {
                self.answered();
                self.remember(name, &value, Kept::Keychain);
                value
            }
            // Nothing in the keychain: it may still be in the file from a time the keychain was not there.
            Ok(None) => {
                self.answered();
                let value = file_get(dir, name).unwrap_or_default();
                self.remember(name, &value, Kept::File);
                value
            }
            Err(error) => {
                self.trouble("read", name, &error);
                match file_get(dir, name) {
                    Some(value) => {
                        self.remember(name, &value, Kept::File);
                        value
                    }
                    // Not known: the keychain may hold it, and is asked again next time.
                    None => String::new(),
                }
            }
        }
    }

    /// Save `value` under `name`; an empty value removes it. The keychain is tried first; the file only
    /// when it cannot take it, and a copy left in the file is removed once the keychain has it.
    pub fn store(&self, dir: &Path, name: &str, value: &str) -> Result<Kept> {
        match self.known(name) {
            Some((known, kept)) if known == value => return Ok(kept),
            // Never read (the keychain could not be asked): saving the other settings with the key still empty
            // must not remove a key the keychain may well hold.
            None if value.is_empty() => return Ok(Kept::Keychain),
            _ => {}
        }
        let kept = match self.keychain.set(name, value) {
            Ok(()) => {
                self.answered();
                if file_get(dir, name).is_some() {
                    file_set(dir, name, "")?;
                }
                Kept::Keychain
            }
            Err(error) => {
                self.trouble("write", name, &error);
                file_set(dir, name, value).map_err(|e| anyhow!("the keychain did not take it ({error}), nor did the file: {e:#}"))?;
                Kept::File
            }
        };
        self.remember(name, value, kept);
        Ok(kept)
    }
}

static SYSTEM: LazyLock<Secrets<keychain::System>> = LazyLock::new(|| Secrets::new(keychain::System));

/// Where the secrets are kept now: in the file if any of them is.
pub fn kept() -> Kept {
    SYSTEM.kept()
}

/// What the system keychain said when it last could not be asked, if it has not answered since.
pub fn problem() -> Option<String> {
    SYSTEM.problem()
}

/// The secret saved under `name`, or an empty string when there is none or it cannot be read now.
pub fn load(dir: &Path, name: &str) -> String {
    SYSTEM.load(dir, name)
}

/// Save `value` under `name` in the system keychain; an empty value removes it. See [`Secrets::store`].
pub fn store(dir: &Path, name: &str, value: &str) -> Result<Kept> {
    SYSTEM.store(dir, name, value)
}

/// The key the file is encrypted with: this machine and this user, never stored anywhere.
fn file_key() -> Key {
    let machine = ["/etc/machine-id", "/var/lib/dbus/machine-id"].iter().find_map(|p| fs::read_to_string(p).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let machine = machine.or_else(|| std::env::var("COMPUTERNAME").ok()).or_else(|| std::env::var("HOSTNAME").ok()).unwrap_or_default();
    // On the iPad the home folder is the app's container, whose path changes when the app is updated; the
    // container itself keeps other apps out.
    let home = if cfg!(target_os = "ios") { String::new() } else { std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default() };
    let mut hash = Sha256::new();
    for part in ["alcyo secrets v1", &machine, &home] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    let digest: [u8; 32] = hash.finalize().into();
    digest.into()
}

fn encrypt(name: &str, value: &str) -> Result<String> {
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| anyhow!("no randomness for the secret: {e}"))?;
    let cipher = ChaCha20Poly1305::new(&file_key());
    // The name is bound in, so one entry cannot be moved to stand in for another.
    let sealed = cipher.encrypt(Nonce::from_slice(&nonce), chacha20poly1305::aead::Payload { msg: value.as_bytes(), aad: name.as_bytes() }).map_err(|_| anyhow!("the secret could not be encrypted"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode([nonce.as_slice(), &sealed].concat()))
}

fn decrypt(name: &str, text: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
    if bytes.len() < 12 {
        return None;
    }
    let (nonce, sealed) = bytes.split_at(12);
    let plain = ChaCha20Poly1305::new(&file_key()).decrypt(Nonce::from_slice(nonce), chacha20poly1305::aead::Payload { msg: sealed, aad: name.as_bytes() }).ok()?;
    String::from_utf8(plain).ok()
}

fn file_entries(dir: &Path) -> Map<String, Value> {
    fs::read_to_string(dir.join(FILE)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

/// A secret from the file. One that does not decrypt (copied from another machine, or damaged) is none.
fn file_get(dir: &Path, name: &str) -> Option<String> {
    file_entries(dir).get(name)?.as_str().and_then(|t| decrypt(name, t))
}

fn file_set(dir: &Path, name: &str, value: &str) -> Result<()> {
    let mut entries = file_entries(dir);
    if value.is_empty() {
        if entries.remove(name).is_none() {
            return Ok(());
        }
    } else {
        entries.insert(name.to_string(), Value::String(encrypt(name, value)?));
    }
    if entries.is_empty() {
        let _ = fs::remove_file(dir.join(FILE));
        return Ok(());
    }
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    let _ = fs::remove_file(&tmp);
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    file.write_all(serde_json::to_string_pretty(&Value::Object(entries))?.as_bytes())?;
    file.sync_all()?;
    fs::rename(&tmp, dir.join(FILE)).context("saving the secrets")?;
    Ok(())
}

/// The system keychain. Tests never touch the real one: they behave as a machine without a keychain.
#[cfg(any(test, not(any(target_os = "linux", target_os = "macos", target_os = "ios", windows))))]
mod keychain {
    pub struct System;

    impl super::Keychain for System {
        fn get(&self, _name: &str) -> Result<Option<String>, String> {
            Err("no keychain here".into())
        }
        fn set(&self, _name: &str, _value: &str) -> Result<(), String> {
            Err("no keychain here".into())
        }
    }
}

#[cfg(all(not(test), any(target_os = "linux", target_os = "macos", windows)))]
mod keychain {
    use super::SERVICE;
    use keyring::{Entry, Error};

    pub struct System;

    impl super::Keychain for System {
        fn get(&self, name: &str) -> Result<Option<String>, String> {
            match Entry::new(SERVICE, name).and_then(|e| e.get_password()) {
                Ok(value) => Ok(Some(value)),
                Err(Error::NoEntry) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }

        fn set(&self, name: &str, value: &str) -> Result<(), String> {
            let entry = Entry::new(SERVICE, name).map_err(|e| e.to_string())?;
            if value.is_empty() {
                return match entry.delete_credential() {
                    Ok(()) | Err(Error::NoEntry) => Ok(()),
                    Err(e) => Err(e.to_string()),
                };
            }
            entry.set_password(value).map_err(|e| e.to_string())?;
            // Read back: a Secret Service that is there but locked can accept nothing.
            match entry.get_password() {
                Ok(back) if back == value => Ok(()),
                Ok(_) => Err("the keychain kept something else".into()),
                Err(e) => Err(format!("saved but could not be read back: {e}")),
            }
        }
    }
}

/// The iPad's keychain, asked directly: an item made the way keyring 3 made it (a generic password, the
/// service and the secret's name as its account), so one saved by 0.34 is found, but readable after the first
/// unlock rather than only while unlocked. iPadOS may start the app ahead of time (prewarming) before the
/// iPad is unlocked, and the key read then would otherwise fail.
#[cfg(all(not(test), target_os = "ios"))]
mod keychain {
    use super::SERVICE;
    use core_foundation::base::TCFType;
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use security_framework::passwords::{delete_generic_password, get_generic_password};
    use security_framework::passwords_options::PasswordOptions;
    use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlock;
    use security_framework_sys::base::{errSecItemNotFound, errSecSuccess};
    use security_framework_sys::item::kSecValueData;
    use security_framework_sys::keychain_item::{SecItemAdd, SecItemUpdate};

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        static kSecAttrAccessible: CFStringRef;
    }

    pub struct System;

    fn why(status: i32) -> String {
        let error = security_framework::base::Error::from_code(status);
        format!("{error} (OSStatus {status})")
    }

    impl super::Keychain for System {
        fn get(&self, name: &str) -> Result<Option<String>, String> {
            match get_generic_password(SERVICE, name) {
                Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| "the saved secret is not text".to_string()),
                Err(e) if e.code() == errSecItemNotFound => Ok(None),
                Err(e) => Err(why(e.code())),
            }
        }

        fn set(&self, name: &str, value: &str) -> Result<(), String> {
            if value.is_empty() {
                return match delete_generic_password(SERVICE, name) {
                    Ok(()) => Ok(()),
                    Err(e) if e.code() == errSecItemNotFound => Ok(()),
                    Err(e) => Err(why(e.code())),
                };
            }
            let query = PasswordOptions::new_generic_password(SERVICE, name).query;
            let what = unsafe {
                vec![
                    (CFString::wrap_under_get_rule(kSecValueData), CFData::from_buffer(value.as_bytes()).into_CFType()),
                    (CFString::wrap_under_get_rule(kSecAttrAccessible), CFString::wrap_under_get_rule(kSecAttrAccessibleAfterFirstUnlock).into_CFType()),
                ]
            };
            // Update the item where there is one (which also makes one saved by 0.34 readable after the first
            // unlock), and add it where there is not.
            let find = CFDictionary::from_CFType_pairs(&query);
            let change = CFDictionary::from_CFType_pairs(&what);
            let status = unsafe { SecItemUpdate(find.as_concrete_TypeRef(), change.as_concrete_TypeRef()) };
            let status = if status == errSecItemNotFound {
                let all: Vec<_> = query.into_iter().chain(what).collect();
                let add = CFDictionary::from_CFType_pairs(&all);
                unsafe { SecItemAdd(add.as_concrete_TypeRef(), std::ptr::null_mut()) }
            } else {
                status
            };
            if status != errSecSuccess {
                return Err(why(status));
            }
            // Read back, so a keychain that says yes and keeps nothing is caught here rather than at the next launch.
            match self.get(name) {
                Ok(Some(back)) if back == value => Ok(()),
                Ok(_) => Err("the keychain kept something else".into()),
                Err(e) => Err(format!("saved but could not be read back: {e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("alcyo-secrets-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    /// A keychain in memory that outlives the [`Secrets`] reading it, as the system's outlives the app, and that
    /// can be made to refuse, as a locked iPad's does.
    #[derive(Clone, Default)]
    struct Fake {
        items: Arc<Mutex<HashMap<String, String>>>,
        locked: Arc<AtomicBool>,
        refuses_writes: Arc<AtomicBool>,
    }

    impl Keychain for Fake {
        fn get(&self, name: &str) -> Result<Option<String>, String> {
            if self.locked.load(Ordering::SeqCst) {
                return Err("interaction not allowed (OSStatus -25308)".into());
            }
            Ok(self.items.lock().unwrap().get(name).cloned())
        }
        fn set(&self, name: &str, value: &str) -> Result<(), String> {
            if self.locked.load(Ordering::SeqCst) || self.refuses_writes.load(Ordering::SeqCst) {
                return Err("missing entitlement (OSStatus -34018)".into());
            }
            let mut items = self.items.lock().unwrap();
            if value.is_empty() {
                items.remove(name);
            } else {
                items.insert(name.to_string(), value.to_string());
            }
            Ok(())
        }
    }

    #[test]
    fn without_a_keychain_the_file_holds_the_secret_encrypted() {
        let d = dir("file");
        assert_eq!(file_get(&d, "api-key"), None);
        file_set(&d, "api-key", "sk-very-secret-123").unwrap();
        let text = fs::read_to_string(d.join(FILE)).unwrap();
        assert!(!text.contains("sk-very-secret"), "never in the clear: {text}");
        assert_eq!(file_get(&d, "api-key").as_deref(), Some("sk-very-secret-123"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Removing the last secret removes the file.
        file_set(&d, "api-key", "").unwrap();
        assert!(!d.join(FILE).exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn an_entry_cannot_stand_in_for_another_or_survive_damage() {
        let sealed = encrypt("api-key", "sk-1").unwrap();
        assert_eq!(decrypt("api-key", &sealed).as_deref(), Some("sk-1"));
        assert_eq!(decrypt("proxy-password", &sealed), None, "bound to its name");
        let mut bytes = base64::engine::general_purpose::STANDARD.decode(&sealed).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(decrypt("api-key", &base64::engine::general_purpose::STANDARD.encode(bytes)), None);
        assert_eq!(decrypt("api-key", "not base64!"), None);
        assert_ne!(encrypt("api-key", "sk-1").unwrap(), sealed, "a fresh nonce each time");
    }

    #[test]
    fn store_and_load_go_to_the_file_when_there_is_no_keychain() {
        let d = dir("store");
        assert_eq!(store(&d, "test-secret", "p@ss").unwrap(), Kept::File);
        assert_eq!(file_get(&d, "test-secret").as_deref(), Some("p@ss"));
        assert_eq!(load(&d, "test-secret"), "p@ss");
        assert_eq!(kept(), Kept::File);
        assert!(problem().is_some(), "the missing keychain is said");
        store(&d, "test-secret", "").unwrap();
        assert_eq!(load(&d, "test-secret"), "");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_key_kept_in_the_keychain_survives_the_app_being_quit() {
        let d = dir("relaunch");
        let keychain = Fake::default();
        let first = Secrets::new(keychain.clone());
        assert_eq!(first.load(&d, "api-key"), "");
        assert_eq!(first.store(&d, "api-key", "sk-first").unwrap(), Kept::Keychain);
        // Typed again over it: the item is replaced, not added beside.
        assert_eq!(first.store(&d, "api-key", "sk-second").unwrap(), Kept::Keychain);
        drop(first);
        // A new launch: nothing remembered but what the keychain holds.
        let second = Secrets::new(keychain.clone());
        assert_eq!(second.load(&d, "api-key"), "sk-second");
        assert_eq!(second.kept(), Kept::Keychain);
        assert!(!d.join(FILE).exists(), "nothing went to the file");
    }

    #[test]
    fn a_keychain_locked_at_launch_is_asked_again_and_its_key_never_removed() {
        let d = dir("locked");
        let keychain = Fake::default();
        Secrets::new(keychain.clone()).store(&d, "api-key", "sk-kept").unwrap();
        // Started before the iPad was unlocked.
        keychain.locked.store(true, Ordering::SeqCst);
        let app = Secrets::new(keychain.clone());
        assert_eq!(app.load(&d, "api-key"), "");
        assert!(app.problem().unwrap().contains("-25308"), "what the keychain said is kept to be shown");
        // Another setting saved meanwhile, with the key still empty, does not remove it.
        app.store(&d, "api-key", "").unwrap();
        keychain.locked.store(false, Ordering::SeqCst);
        assert_eq!(keychain.items.lock().unwrap().get("api-key").map(String::as_str), Some("sk-kept"));
        // Unlocked: asked again, found, and the problem gone.
        assert_eq!(app.load(&d, "api-key"), "sk-kept");
        assert_eq!(app.problem(), None);
        // Once read, an empty value is a choice to remove it.
        app.store(&d, "api-key", "").unwrap();
        assert_eq!(Secrets::new(keychain).load(&d, "api-key"), "");
    }

    #[test]
    fn a_keychain_that_refuses_is_said_and_the_file_takes_the_key() {
        let d = dir("refuses");
        let keychain = Fake::default();
        keychain.refuses_writes.store(true, Ordering::SeqCst);
        let app = Secrets::new(keychain.clone());
        assert_eq!(app.load(&d, "api-key"), "");
        assert_eq!(app.store(&d, "api-key", "sk-in-file").unwrap(), Kept::File);
        assert!(app.problem().unwrap().contains("-34018"));
        assert_eq!(app.kept(), Kept::File);
        // Next launch: the keychain has nothing, the file has it.
        assert_eq!(Secrets::new(keychain.clone()).load(&d, "api-key"), "sk-in-file");
        // Once the keychain takes it, the file's copy goes.
        keychain.refuses_writes.store(false, Ordering::SeqCst);
        let later = Secrets::new(keychain.clone());
        assert_eq!(later.load(&d, "api-key"), "sk-in-file");
        assert_eq!(later.store(&d, "api-key", "sk-new").unwrap(), Kept::Keychain);
        assert_eq!(file_get(&d, "api-key"), None);
        assert_eq!(later.problem(), None);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn neither_keychain_nor_file_taking_it_is_an_error() {
        let base = dir("nowhere");
        fs::create_dir_all(&base).unwrap();
        // A file where the folder should be: nothing can be written under it.
        let blocked = base.join("blocked");
        fs::write(&blocked, b"").unwrap();
        let keychain = Fake::default();
        keychain.refuses_writes.store(true, Ordering::SeqCst);
        let app = Secrets::new(keychain);
        let error = app.store(&blocked, "api-key", "sk-lost").unwrap_err().to_string();
        assert!(error.contains("-34018"), "{error}");
        assert!(!error.contains("sk-lost"), "never the secret in an error: {error}");
        let _ = fs::remove_dir_all(base);
    }
}
