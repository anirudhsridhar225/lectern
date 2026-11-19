//! Device secrets: the P2P identity key (and, until removed, an old sign-in token).
//!
//! They live outside the database so a copied or backed-up `lectern.db` doesn't carry
//! them (a copied P2P key would let another machine act as this device).
//!
//! | Platform        | Store                                                              |
//! |-----------------|--------------------------------------------------------------------|
//! | Linux           | Secret Service only. If it isn't running, the app refuses to work  |
//! |                 | until it is (see `status` and the frontend's keyring gate).        |
//! | macOS / Windows | OS keychain; the database if the keychain refuses.                  |
//! | iOS             | Keychain, `AfterFirstUnlockThisDeviceOnly` (not in backups/iCloud). |
//! | Android         | App database, sealed with a non-exportable Android Keystore key     |
//! |                 | (`KeystorePlugin.kt`); only ciphertext is stored.                   |
//!
//! Values written to the database by older builds are moved into the store on first read.
use rusqlite::Connection;
use serde::Serialize;

use crate::db::{meta_get, meta_set};

/// Service name of entries in the OS store.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub const SERVICE: &str = "app.lectern.reader";

#[derive(Debug, Clone, Copy)]
pub enum Secret {
    /// iroh ed25519 key (hex). Losing it only means pairing again.
    P2pKey,
    /// Sign-in token from builds that had accounts. Only ever deleted (`forget_account`).
    RefreshToken,
    /// Throwaway entry for tests against the real OS store.
    #[cfg(test)]
    Test,
}

impl Secret {
    /// Account name in the OS store. `refresh-token` predates this module; keep it.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    fn account(self) -> &'static str {
        match self {
            Secret::P2pKey => "p2p-secret-key",
            Secret::RefreshToken => "refresh-token",
            #[cfg(test)]
            Secret::Test => "test-entry",
        }
    }

    /// Where older builds (and fallback platforms) keep it in `meta`.
    fn meta_key(self) -> &'static str {
        match self {
            Secret::P2pKey => "p2p_secret_key",
            Secret::RefreshToken => "refresh_token",
            #[cfg(test)]
            Secret::Test => "test_entry",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// The OS secret store can't be reached (Linux: no Secret Service running).
    #[error("the system keyring is not available: {0}")]
    Unavailable(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl From<rusqlite::Error> for SecretError {
    fn from(e: rusqlite::Error) -> Self {
        SecretError::Other(e.into())
    }
}

pub type SecretResult<T> = Result<T, SecretError>;

/// `db` is the caller's (already locked) app database, used for migration and on
/// platforms that fall back to it.
pub trait SecretStore: Send + Sync {
    fn get(&self, db: &Connection, s: Secret) -> SecretResult<Option<String>>;
    fn set(&self, db: &Connection, s: Secret, value: &str) -> SecretResult<()>;
    fn delete(&self, db: &Connection, s: Secret) -> SecretResult<()>;
}

/// The platform store described in the module docs.
pub struct OsSecrets;

fn db_get(db: &Connection, s: Secret) -> SecretResult<Option<String>> {
    Ok(meta_get(db, s.meta_key())?.filter(|v| !v.is_empty()))
}

fn db_set(db: &Connection, s: Secret, value: &str) -> SecretResult<()> {
    Ok(meta_set(db, s.meta_key(), value)?)
}

#[cfg(not(target_os = "android"))]
impl SecretStore for OsSecrets {
    fn get(&self, db: &Connection, s: Secret) -> SecretResult<Option<String>> {
        match platform::get(s) {
            Ok(Some(v)) => Ok(Some(v)),
            Ok(None) => {
                // Migrate a value an older build left in the database.
                let Some(old) = db_get(db, s)? else { return Ok(None) };
                if platform::HAS_STORE {
                    platform::set(s, &old)?;
                    db_set(db, s, "")?;
                }
                Ok(Some(old))
            }
            Err(e) if platform::DB_FALLBACK => match meta_get(db, s.meta_key())? {
                Some(v) if !v.is_empty() => {
                    eprintln!("keychain read failed, using the app database: {e}");
                    Ok(Some(v))
                }
                // An empty row means the value was moved into the keychain: it exists, we
                // just can't read it now (denied prompt, locked keychain). Saying "none"
                // would make the caller mint a new identity and drop every pairing.
                Some(_) => Err(e),
                // Never stored anywhere: a first run, so creating it (in the database,
                // via `set`'s fallback) is fine.
                None => Ok(None),
            },
            Err(e) => Err(e),
        }
    }

    fn set(&self, db: &Connection, s: Secret, value: &str) -> SecretResult<()> {
        match platform::set(s, value) {
            Ok(()) if platform::HAS_STORE => db_set(db, s, ""),
            Ok(()) => db_set(db, s, value),
            Err(e) if platform::DB_FALLBACK => {
                eprintln!("keychain write failed, using the app database: {e}");
                db_set(db, s, value)
            }
            Err(e) => Err(e),
        }
    }

    fn delete(&self, db: &Connection, s: Secret) -> SecretResult<()> {
        let r = platform::delete(s);
        db_set(db, s, "")?;
        match r {
            Err(e) if !platform::DB_FALLBACK => Err(e),
            _ => Ok(()),
        }
    }
}

/// Lectern no longer has accounts or a sync server. Once per install, drop what a build
/// that had them left behind: the sign-in token and the account details. Best effort:
/// nothing here is needed any more, so failures are only logged.
pub fn forget_account(db: &Connection) {
    forget_account_in(db, &OsSecrets)
}

fn forget_account_in(db: &Connection, store: &dyn SecretStore) {
    const DONE: &str = "accounts_removed";
    if matches!(meta_get(db, DONE), Ok(Some(_))) {
        return;
    }
    let had_token = matches!(db_get(db, Secret::RefreshToken), Ok(Some(_)))
        || matches!(meta_get(db, "sync_url"), Ok(Some(ref u)) if !u.is_empty());
    if had_token {
        if let Err(e) = store.delete(db, Secret::RefreshToken) {
            eprintln!("couldn't remove the old sign-in token: {e}");
        }
    }
    let result = db.execute_batch(
        "DELETE FROM meta WHERE key IN ('sync_url', 'sync_cursor', 'last_sync', 'sync_error',
             'account_email', 'account_name', 'account_user_id', 'refresh_token');",
    );
    match result.and_then(|_| meta_set(db, DONE, "1")) {
        Ok(()) => {}
        Err(e) => eprintln!("couldn't clear old account data: {e}"),
    }
}

#[derive(Serialize)]
pub struct StoreStatus {
    pub available: bool,
    /// Why not, for the gate screen.
    pub detail: String,
    /// Platform the gate's instructions are for (`linux`, ...).
    pub os: &'static str,
}

/// Whether the OS secret store is usable. Only Linux can say no (the others fall back
/// or always have one).
pub fn status() -> StoreStatus {
    let (available, detail) = match platform::probe() {
        Ok(()) => (true, String::new()),
        Err(e) => (false, e.to_string()),
    };
    StoreStatus { available, detail, os: std::env::consts::OS }
}

#[tauri::command]
pub fn secret_store_status() -> StoreStatus {
    status()
}

// ---- Platform backends ----------------------------------------------------

/// keyring errors that mean "the store itself isn't there" rather than "no such entry".
#[cfg(desktop)]
fn classify(e: keyring::Error) -> SecretError {
    match e {
        keyring::Error::PlatformFailure(e) | keyring::Error::NoStorageAccess(e) => {
            SecretError::Unavailable(e.to_string())
        }
        other => SecretError::Other(other.into()),
    }
}

#[cfg(desktop)]
mod platform {
    use super::*;

    /// A real OS store exists, so migrated values leave the database.
    pub const HAS_STORE: bool = true;
    /// Linux refuses to fall back: the user must start a keyring.
    pub const DB_FALLBACK: bool = !cfg!(target_os = "linux");

    fn entry(s: Secret) -> SecretResult<keyring::Entry> {
        keyring::Entry::new(SERVICE, s.account()).map_err(classify)
    }

    pub fn get(s: Secret) -> SecretResult<Option<String>> {
        match entry(s)?.get_password() {
            Ok(v) => Ok(Some(v).filter(|v| !v.is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }

    pub fn set(s: Secret, value: &str) -> SecretResult<()> {
        entry(s)?.set_password(value).map_err(classify)
    }

    pub fn delete(s: Secret) -> SecretResult<()> {
        match entry(s)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(classify(e)),
        }
    }

    pub fn probe() -> SecretResult<()> {
        if !cfg!(target_os = "linux") {
            return Ok(());
        }
        // A lookup that reaches the Secret Service answers NoEntry or a value; anything
        // else (no D-Bus, no service, no default collection) means it isn't usable.
        match keyring::Entry::new(SERVICE, "probe").map_err(classify)?.get_password() {
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(classify(e)),
        }
    }
}

#[cfg(target_os = "ios")]
mod platform {
    use super::*;
    use security_framework::{
        access_control::{ProtectionMode, SecAccessControl},
        passwords::{delete_generic_password_options, generic_password, set_generic_password_options},
        passwords_options::PasswordOptions,
    };

    pub const HAS_STORE: bool = true;
    pub const DB_FALLBACK: bool = false;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

    fn opts(s: Secret) -> PasswordOptions {
        PasswordOptions::new_generic_password(SERVICE, s.account())
    }

    fn err(e: security_framework::base::Error) -> SecretError {
        SecretError::Other(anyhow::anyhow!("keychain: {e}"))
    }

    pub fn get(s: Secret) -> SecretResult<Option<String>> {
        match generic_password(opts(s)) {
            Ok(bytes) => Ok(Some(String::from_utf8(bytes).map_err(|e| SecretError::Other(e.into()))?)),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(e) => Err(err(e)),
        }
    }

    pub fn set(s: Secret, value: &str) -> SecretResult<()> {
        // Replace rather than update, so the protection class is always ours.
        delete(s)?;
        let mut o = opts(s);
        // Readable after the first unlock (background sync), never restored onto another
        // device from a backup.
        let access =
            SecAccessControl::create_with_protection(Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly), 0)
                .map_err(err)?;
        o.set_access_control(access);
        set_generic_password_options(value.as_bytes(), o).map_err(err)
    }

    pub fn delete(s: Secret) -> SecretResult<()> {
        match delete_generic_password_options(opts(s)) {
            Err(e) if e.code() != ERR_SEC_ITEM_NOT_FOUND => Err(err(e)),
            _ => Ok(()),
        }
    }

    pub fn probe() -> SecretResult<()> {
        Ok(())
    }
}

/// Android: the value lives in the app database under `<meta key>_sealed`, encrypted
/// by the Keystore plugin. A sealed value that can never open here (the key is gone, e.g.
/// a database restored onto another phone) counts as missing: a new identity, or signed
/// out. Any other failure is an error, so P2P doesn't start rather than replacing the
/// device's identity.
#[cfg(target_os = "android")]
impl SecretStore for OsSecrets {
    fn get(&self, db: &Connection, s: Secret) -> SecretResult<Option<String>> {
        let sealed_key = format!("{}_sealed", s.meta_key());
        if let Some(sealed) = meta_get(db, &sealed_key)?.filter(|v| !v.is_empty()) {
            return match keystore::open(&sealed) {
                Ok(v) => Ok(Some(v)),
                Err(keystore::OpenError::KeyGone) => {
                    eprintln!("keystore: {} was sealed by a key this device no longer has", s.meta_key());
                    Ok(None)
                }
                Err(keystore::OpenError::Other(e)) => Err(e.into()),
            };
        }
        // Plaintext left by an older build: seal it now.
        let Some(old) = db_get(db, s)? else { return Ok(None) };
        self.set(db, s, &old)?;
        Ok(Some(old))
    }

    fn set(&self, db: &Connection, s: Secret, value: &str) -> SecretResult<()> {
        let sealed = keystore::seal(value)?;
        meta_set(db, &format!("{}_sealed", s.meta_key()), &sealed)?;
        db_set(db, s, "")
    }

    fn delete(&self, db: &Connection, s: Secret) -> SecretResult<()> {
        meta_set(db, &format!("{}_sealed", s.meta_key()), "")?;
        db_set(db, s, "")
    }
}

#[cfg(target_os = "android")]
mod platform {
    use super::*;

    pub fn probe() -> SecretResult<()> {
        Ok(())
    }
}

/// Bridge to `KeystorePlugin.kt` (gen/android/app/src/main/java/app/lectern/reader).
#[cfg(target_os = "android")]
pub mod keystore {
    use std::sync::OnceLock;

    use serde::Deserialize;
    use tauri::{
        plugin::{Builder, PluginHandle, TauriPlugin},
        Wry,
    };

    static HANDLE: OnceLock<PluginHandle<Wry>> = OnceLock::new();

    pub fn init() -> TauriPlugin<Wry> {
        Builder::new("keystore")
            .setup(|_app, api| {
                let handle = api.register_android_plugin("app.lectern.reader", "KeystorePlugin")?;
                let _ = HANDLE.set(handle);
                Ok(())
            })
            .build()
    }

    fn handle() -> anyhow::Result<&'static PluginHandle<Wry>> {
        HANDLE.get().ok_or_else(|| anyhow::anyhow!("keystore plugin not initialised"))
    }

    #[derive(Deserialize)]
    struct Sealed {
        sealed: String,
    }

    #[derive(Deserialize)]
    struct Opened {
        plaintext: String,
    }

    pub fn seal(plaintext: &str) -> anyhow::Result<String> {
        let r: Sealed = handle()?.run_mobile_plugin("seal", serde_json::json!({ "plaintext": plaintext }))?;
        Ok(r.sealed)
    }

    pub enum OpenError {
        /// No key on this device can open it (`KEY_GONE` from the plugin).
        KeyGone,
        Other(anyhow::Error),
    }

    pub fn open(sealed: &str) -> Result<String, OpenError> {
        use tauri::plugin::mobile::PluginInvokeError;
        let r: Result<Opened, _> =
            handle().map_err(OpenError::Other)?.run_mobile_plugin("open", serde_json::json!({ "sealed": sealed }));
        match r {
            Ok(r) => Ok(r.plaintext),
            Err(PluginInvokeError::InvokeRejected(e)) if e.code.as_deref() == Some("KEY_GONE") => {
                Err(OpenError::KeyGone)
            }
            Err(e) => Err(OpenError::Other(e.into())),
        }
    }
}

/// In-memory store for tests: one per simulated device.
#[cfg(test)]
#[derive(Default)]
pub struct MemorySecrets(std::sync::Mutex<std::collections::HashMap<&'static str, String>>);

#[cfg(test)]
impl SecretStore for MemorySecrets {
    fn get(&self, _: &Connection, s: Secret) -> SecretResult<Option<String>> {
        Ok(self.0.lock().unwrap().get(s.account()).cloned())
    }

    fn set(&self, _: &Connection, s: Secret, value: &str) -> SecretResult<()> {
        self.0.lock().unwrap().insert(s.account(), value.to_string());
        Ok(())
    }

    fn delete(&self, _: &Connection, s: Secret) -> SecretResult<()> {
        self.0.lock().unwrap().remove(s.account());
        Ok(())
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;

    #[test]
    fn forget_account_clears_the_old_sign_in_once() {
        let (db, _dir) = crate::db::testutil::temp_db();
        let store = MemorySecrets::default();
        store.set(&db, Secret::RefreshToken, "rt").unwrap();
        store.set(&db, Secret::P2pKey, "key").unwrap();
        for (k, v) in [("sync_url", "https://lectern.example"), ("sync_cursor", "9"), ("account_email", "a@b.c")] {
            meta_set(&db, k, v).unwrap();
        }
        forget_account_in(&db, &store);
        assert_eq!(store.get(&db, Secret::RefreshToken).unwrap(), None, "token gone");
        assert_eq!(store.get(&db, Secret::P2pKey).unwrap().as_deref(), Some("key"), "device identity kept");
        for k in ["sync_url", "sync_cursor", "account_email"] {
            assert_eq!(meta_get(&db, k).unwrap(), None, "{k}");
        }
        // Only once: later runs leave the store alone.
        store.set(&db, Secret::RefreshToken, "again").unwrap();
        forget_account_in(&db, &store);
        assert_eq!(store.get(&db, Secret::RefreshToken).unwrap().as_deref(), Some("again"));
    }

    #[test]
    fn missing_store_is_unavailable_but_missing_entry_is_not() {
        let e = classify(keyring::Error::PlatformFailure("no D-Bus".into()));
        assert!(matches!(e, SecretError::Unavailable(m) if m.contains("D-Bus")));
        let e = classify(keyring::Error::NoStorageAccess("locked".into()));
        assert!(matches!(e, SecretError::Unavailable(_)));
        assert!(matches!(classify(keyring::Error::TooLong("x".into(), 1)), SecretError::Other(_)));
    }

    #[test]
    fn linux_never_falls_back_to_the_database() {
        assert_eq!(platform::DB_FALLBACK, !cfg!(target_os = "linux"));
    }

    /// Needs a running keyring: `cargo test -p lectern --lib secrets -- --ignored`
    #[test]
    #[ignore]
    fn real_keyring_round_trip_and_migration() {
        let (db, _dir) = crate::db::testutil::temp_db();
        let _ = OsSecrets.delete(&db, Secret::Test);
        assert!(status().available, "{}", status().detail);
        assert_eq!(OsSecrets.get(&db, Secret::Test).unwrap(), None);

        // An older build left it in the database: first read moves it to the keyring.
        meta_set(&db, "test_entry", "from-db").unwrap();
        assert_eq!(OsSecrets.get(&db, Secret::Test).unwrap().as_deref(), Some("from-db"));
        assert_eq!(meta_get(&db, "test_entry").unwrap().as_deref(), Some(""), "gone from the db");
        assert_eq!(platform::get(Secret::Test).unwrap().as_deref(), Some("from-db"));

        OsSecrets.set(&db, Secret::Test, "v2").unwrap();
        assert_eq!(OsSecrets.get(&db, Secret::Test).unwrap().as_deref(), Some("v2"));
        assert_eq!(meta_get(&db, "test_entry").unwrap().as_deref(), Some(""), "never written to the db");
        OsSecrets.delete(&db, Secret::Test).unwrap();
        assert_eq!(OsSecrets.get(&db, Secret::Test).unwrap(), None);
    }

    /// Run with no session bus to simulate "no keyring":
    /// `DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent LECTERN_EXPECT_NO_KEYRING=1 cargo test -p lectern --lib secrets -- --ignored`
    #[test]
    #[ignore]
    fn without_a_keyring_linux_refuses_instead_of_using_the_db() {
        if std::env::var_os("LECTERN_EXPECT_NO_KEYRING").is_none() || !cfg!(target_os = "linux") {
            return;
        }
        let (db, _dir) = crate::db::testutil::temp_db();
        let s = status();
        assert!(!s.available);
        assert!(!s.detail.is_empty());
        assert!(matches!(OsSecrets.set(&db, Secret::Test, "x"), Err(SecretError::Unavailable(_))));
        assert_eq!(meta_get(&db, "test_entry").unwrap(), None, "nothing leaked into the db");
        assert!(matches!(OsSecrets.get(&db, Secret::Test), Err(SecretError::Unavailable(_))));
    }
}
