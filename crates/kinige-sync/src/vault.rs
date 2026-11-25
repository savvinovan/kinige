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
use sha2::{Digest, Sha256};
use std::path::Path;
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
    }
}

impl SecretVault for NativeVault {
    fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError> {
        let _serial = self.serial.lock().map_err(|_| VaultError::Unavailable)?;
        let result = native::load(&self.service, slot_name(slot));
        #[cfg(target_os = "linux")]
        return match (slot, result) {
            (SecretSlot::Session, Ok(Some(secret))) => {
                self.fallback.remove()?;
                self.used_file.store(false, Ordering::Relaxed);
                Ok(Some(secret))
            }
            (SecretSlot::Session, Ok(None)) => {
                let Some(secret) = self.fallback.read()? else {
                    return Ok(None);
                };
                native::replace(&self.service, slot_name(slot), &secret)?;
                self.fallback.remove()?;
                self.used_file.store(false, Ordering::Relaxed);
                Ok(Some(secret))
            }
            (SecretSlot::Session, Err(VaultError::Unsupported)) => {
                self.used_file.store(true, Ordering::Relaxed);
                self.fallback.read()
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
            (SecretSlot::Session, Ok(())) => {
                self.fallback.remove()?;
                self.used_file.store(false, Ordering::Relaxed);
                Ok(())
            }
            (SecretSlot::Session, Err(VaultError::Unsupported)) => {
                self.fallback.replace(bytes)?;
                self.used_file.store(true, Ordering::Relaxed);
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
            (SecretSlot::Session, Ok(()) | Err(VaultError::Unsupported)) => self.fallback.remove(),
            (_, result) => result,
        };
        #[cfg(not(target_os = "linux"))]
        result
    }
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
}
