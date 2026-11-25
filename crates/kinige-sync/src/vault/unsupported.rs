use super::{SecretBytes, VaultError};

pub(super) fn load(_: &str, _: &str) -> Result<Option<SecretBytes>, VaultError> {
    Err(VaultError::Unsupported)
}

pub(super) fn replace(_: &str, _: &str, _: &SecretBytes) -> Result<(), VaultError> {
    Err(VaultError::Unsupported)
}

pub(super) fn remove(_: &str, _: &str) -> Result<(), VaultError> {
    Err(VaultError::Unsupported)
}
