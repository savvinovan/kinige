//! The native credential slots for one journal. The Linux file fallback applies only to the saved session (§8.8).

#[cfg(target_os = "macos")]
#[path = "vault/macos.rs"]
mod native;
#[cfg(target_os = "windows")]
#[path = "vault/windows.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "vault/linux.rs"]
mod native;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
#[path = "vault/unsupported.rs"]
mod native;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod private_file;

use crate::{SecretSlot, SecretVault, VaultError};
use kinige_crypto::secret::SecretBytes;
use kinige_store::Store;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

// The Windows Generic Credential limit is 2560. Both formats fit within this limit on every platform.
const MAX_SECRET: usize = 2560;

/// Durable local slots under an app namespace and the canonical journal directory.
pub struct NativeVault {
    service: String,
    #[cfg(target_os = "linux")]
    fallback: private_file::PrivateFile,
    used_file: AtomicBool,
    serial: Mutex<()>,
}

impl NativeVault {
    pub fn new(app_id: &str, data_dir: &Path) -> Result<Self, VaultError> {
        if app_id.is_empty()
            || app_id.len() > 128
            || !app_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        {
            return Err(VaultError::Corrupt);
        }
        let directory = data_dir
            .canonicalize()
            .map_err(|_| VaultError::Unavailable)?;
        let fingerprint = fingerprint(&directory);
        let fingerprint = kinige_domain::attachment::hex_lower(&fingerprint);
        Ok(Self {
            service: format!("{app_id}.sync.{fingerprint}"),
            #[cfg(target_os = "linux")]
            fallback: private_file::PrivateFile::new(directory.join("sync-secrets")),
            used_file: AtomicBool::new(false),
            serial: Mutex::new(()),
        })
    }

    /// The journal should explain the file fallback when this flag is set.
    pub fn using_file_fallback(&self) -> bool {
        self.used_file.load(Ordering::Relaxed)
    }
}

// These platform representations keep the credential names stable across application upgrades.
fn fingerprint(directory: &Path) -> sha2::digest::Output<Sha256> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Sha256::digest(directory.as_os_str().as_bytes())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut digest = Sha256::new();
        for unit in directory.as_os_str().encode_wide() {
            digest.update(unit.to_le_bytes());
        }
        digest.finalize()
    }
    #[cfg(not(any(unix, windows)))]
    {
        Sha256::digest(directory.as_os_str().as_encoded_bytes())
    }
}

fn slot_name(slot: SecretSlot) -> &'static str {
    match slot {
        SecretSlot::Session => "session",
        SecretSlot::PendingCredentials => "pending-credentials",
        SecretSlot::DeviceIdentity => "device-identity",
        SecretSlot::OpenRouterKey => "openrouter-api-key",
    }
}

impl SecretVault for NativeVault {
    fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError> {
        let _serial = self.serial.lock().map_err(|_| VaultError::Unavailable)?;
        let result = native::load(&self.service, slot_name(slot));
        #[cfg(target_os = "linux")]
        return match (slot, result) {
            (
                SecretSlot::Session | SecretSlot::DeviceIdentity | SecretSlot::OpenRouterKey,
                Ok(Some(secret)),
            ) => {
                let _ = self.fallback.remove(slot_name(slot));
                self.show_fallback(slot, false);
                Ok(Some(secret))
            }
            (
                SecretSlot::Session | SecretSlot::DeviceIdentity | SecretSlot::OpenRouterKey,
                Ok(None),
            ) => {
                let Some(secret) = self.fallback.read(slot_name(slot))? else {
                    self.show_fallback(slot, false);
                    return Ok(None);
                };
                native::replace(&self.service, slot_name(slot), &secret)?;
                let _ = self.fallback.remove(slot_name(slot));
                self.show_fallback(slot, false);
                Ok(Some(secret))
            }
            (
                SecretSlot::Session | SecretSlot::DeviceIdentity | SecretSlot::OpenRouterKey,
                Err(VaultError::Unsupported),
            ) => {
                let found = self.fallback.read(slot_name(slot))?;
                self.show_fallback(slot, found.is_some());
                Ok(found)
            }
            (SecretSlot::PendingCredentials, Err(VaultError::Unsupported)) => Ok(None),
            (_, result) => result,
        };
        #[cfg(not(target_os = "linux"))]
        result
    }

    fn replace(&self, slot: SecretSlot, bytes: &SecretBytes) -> Result<(), VaultError> {
        if bytes.is_empty() || bytes.len() > MAX_SECRET {
            return Err(VaultError::Corrupt);
        }
        let _serial = self.serial.lock().map_err(|_| VaultError::Unavailable)?;
        let result = native::replace(&self.service, slot_name(slot), bytes);
        #[cfg(target_os = "linux")]
        return match (slot, result) {
            (
                SecretSlot::Session | SecretSlot::DeviceIdentity | SecretSlot::OpenRouterKey,
                Ok(()),
            ) => {
                let _ = self.fallback.remove(slot_name(slot));
                self.show_fallback(slot, false);
                Ok(())
            }
            (
                SecretSlot::Session | SecretSlot::DeviceIdentity | SecretSlot::OpenRouterKey,
                Err(VaultError::Unsupported),
            ) => {
                self.fallback.replace(slot_name(slot), bytes)?;
                self.show_fallback(slot, true);
                Ok(())
            }
            (_, result) => result,
        };
        #[cfg(not(target_os = "linux"))]
        result
    }

    fn remove(&self, slot: SecretSlot) -> Result<(), VaultError> {
        let _serial = self.serial.lock().map_err(|_| VaultError::Unavailable)?;
        let result = native::remove(&self.service, slot_name(slot));
        #[cfg(target_os = "linux")]
        return match (slot, result) {
            (
                SecretSlot::Session | SecretSlot::DeviceIdentity | SecretSlot::OpenRouterKey,
                Ok(()) | Err(VaultError::Unsupported),
            ) => {
                let removed = self.fallback.remove(slot_name(slot));
                if removed.is_ok() {
                    self.show_fallback(slot, false);
                }
                removed
            }
            (_, result) => result,
        };
        #[cfg(not(target_os = "linux"))]
        result
    }
}

#[cfg(target_os = "linux")]
impl NativeVault {
    fn show_fallback(&self, slot: SecretSlot, used: bool) {
        if matches!(slot, SecretSlot::Session | SecretSlot::OpenRouterKey) {
            self.used_file.store(used, Ordering::Relaxed);
        }
    }
}

/// Keep the local clock namespace distinct from a copy whose native device identity is missing or different.
pub async fn claim_device_identity(
    vault: Arc<dyn SecretVault>,
    store: Store,
) -> Result<(), VaultError> {
    tokio::task::spawn_blocking(move || {
        let saved = vault.load(SecretSlot::DeviceIdentity)?;
        let parsed = saved
            .as_ref()
            .and_then(|bytes| std::str::from_utf8(bytes.as_slice()).ok());
        let id = store
            .reconcile_sync_device_identity(parsed)
            .map_err(|_| VaultError::Unavailable)?;
        if parsed != Some(id.as_str()) {
            vault.replace(
                SecretSlot::DeviceIdentity,
                &SecretBytes::new(id.into_bytes()),
            )?;
        }
        Ok(())
    })
    .await
    .map_err(|_| VaultError::Unavailable)?
}

fn validate(bytes: Vec<u8>) -> Result<SecretBytes, VaultError> {
    let bytes = SecretBytes::new(bytes);
    if bytes.is_empty() || bytes.len() > MAX_SECRET {
        return Err(VaultError::Corrupt);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinige_crypto::secret::DekKey;
    use kinige_crypto::{Dek, envelope};
    use kinige_domain::groups::INBOX_ID;
    use kinige_store::{BindingStage, Now, OutboxEntry, PullPage, StoreOptions};

    #[test]
    fn fixed_slot_names_are_scoped_to_an_app_and_journal_without_exposing_the_path() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let installed = NativeVault::new("example.kinige", first.path()).unwrap();
        let different_install = NativeVault::new("example.kinige.dev", first.path()).unwrap();
        let different_journal = NativeVault::new("example.kinige", second.path()).unwrap();
        assert_ne!(installed.service, different_install.service);
        assert_ne!(installed.service, different_journal.service);
        assert!(!installed.service.contains(first.path().to_str().unwrap()));
        assert!(matches!(
            NativeVault::new("../../invalid", first.path()),
            Err(VaultError::Corrupt)
        ));
    }

    #[tokio::test]
    async fn opening_a_copied_sqlite_database_uses_new_stamps_and_keeps_its_sealed_operations() {
        let first = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let original_path = first.path().join("kinige.db");
        let copy_path = copy.path().join("kinige.db");
        let account = "a261e4bf-bae7-4845-bfe9-9eea4e4cd15a";
        let dek = Dek::new(1, DekKey::from_bytes([4; 32])).unwrap();
        let now = Now::system();
        let first_vault = Arc::new(IdentityVault::default());
        let store = journal(&original_path);
        claim_device_identity(first_vault.clone(), store.clone())
            .await
            .unwrap();
        store.install_sync_key(account, dek.clone()).unwrap();
        store.start_binding_generation(9, 0).unwrap();
        store
            .apply_sync_page(
                PullPage {
                    generation: 9,
                    after: 0,
                    next: 0,
                    head: 0,
                    epoch: 0,
                    items: Vec::new(),
                },
                &now,
            )
            .unwrap();
        for _ in 0..4 {
            store.queue_binding_batch(100, &now).unwrap();
        }
        assert_eq!(
            store.sync_position().unwrap().unwrap().binding,
            BindingStage::Complete
        );
        let sent = store
            .send_message(INBOX_ID, "Before making a copy", &now)
            .unwrap();
        let pending = by_entity(&store, &sent.id);
        let original_id = first_vault
            .load(SecretSlot::DeviceIdentity)
            .unwrap()
            .unwrap();
        assert!(
            stamp_of(&pending)
                .as_bytes()
                .ends_with(original_id.as_slice())
        );
        store.run_maintenance(&now).unwrap();
        let backups = kinige_store::backups(&original_path);
        let snapshot = kinige_store::backups_dir(&original_path).join(&backups[0].name);
        drop(store);
        std::fs::copy(snapshot, &copy_path).unwrap();

        let store = journal(&copy_path);
        let copy_vault = Arc::new(IdentityVault::default());
        claim_device_identity(copy_vault.clone(), store.clone())
            .await
            .unwrap();
        claim_device_identity(copy_vault.clone(), store.clone())
            .await
            .unwrap();
        store.install_sync_key(account, dek).unwrap();
        assert_eq!(by_entity(&store, &sent.id).envelope, pending.envelope);
        let new = store.send_message(INBOX_ID, "From the copy", &now).unwrap();
        let new_id = copy_vault
            .load(SecretSlot::DeviceIdentity)
            .unwrap()
            .unwrap();
        assert_ne!(new_id.as_slice(), original_id.as_slice());
        assert!(
            stamp_of(&by_entity(&store, &new.id))
                .as_bytes()
                .ends_with(new_id.as_slice())
        );
    }

    #[derive(Default)]
    struct IdentityVault(Mutex<Option<Vec<u8>>>);

    impl SecretVault for IdentityVault {
        fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError> {
            assert_eq!(slot, SecretSlot::DeviceIdentity);
            Ok(self.0.lock().unwrap().clone().map(SecretBytes::new))
        }
        fn replace(&self, slot: SecretSlot, value: &SecretBytes) -> Result<(), VaultError> {
            assert_eq!(slot, SecretSlot::DeviceIdentity);
            *self.0.lock().unwrap() = Some(value.as_slice().to_vec());
            Ok(())
        }
        fn remove(&self, slot: SecretSlot) -> Result<(), VaultError> {
            assert_eq!(slot, SecretSlot::DeviceIdentity);
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    fn journal(path: &Path) -> Store {
        let mut options = StoreOptions::new(path, None);
        options.start_mirror = false;
        options.start_maintenance = false;
        Store::open(options).unwrap()
    }

    fn by_entity(store: &Store, id: &str) -> OutboxEntry {
        store
            .sync_outbox(20)
            .unwrap()
            .into_iter()
            .rev()
            .find(|row| header(row).id == id)
            .unwrap()
    }

    fn stamp_of(row: &OutboxEntry) -> String {
        header(row).groups.remove("core").unwrap().h
    }

    fn header(row: &OutboxEntry) -> kinige_crypto::header::Header {
        kinige_crypto::header::Header::parse(envelope::peek(&row.envelope).unwrap().header).unwrap()
    }
}
