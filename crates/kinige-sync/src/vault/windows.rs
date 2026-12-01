#![allow(unsafe_code)] // The three Win32 Credential Manager calls with scoped ownership of their buffers.

use super::{MAX_SECRET, SecretBytes, VaultError, validate};
use std::ptr::{self, NonNull};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_NOT_FOUND};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

pub(super) fn load(service: &str, slot: &str) -> Result<Option<SecretBytes>, VaultError> {
    let name = name(service, slot);
    let mut credential = ptr::null_mut();
    // SAFETY: name is NUL-terminated and credential is an initialized out-parameter.
    let found = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
    if found == 0 {
        return missing_or_error();
    }
    let item = Item(NonNull::new(credential).ok_or(VaultError::Corrupt)?);
    // SAFETY: CredReadW returned an owned CREDENTIALW allocation, still held by Item.
    let credential = unsafe { item.0.as_ref() };
    let size = credential.CredentialBlobSize as usize;
    if size == 0 || size > MAX_SECRET || credential.CredentialBlob.is_null() {
        return Err(VaultError::Corrupt);
    }
    // SAFETY: the blob points to CredentialBlobSize bytes inside the owned allocation.
    let bytes = unsafe { std::slice::from_raw_parts_mut(credential.CredentialBlob, size) };
    let value = validate(bytes.to_vec()).map(Some);
    for byte in bytes {
        // SAFETY: the mutable slice owns this byte until CredFree in Item::drop.
        unsafe { ptr::write_volatile(byte, 0) };
    }
    value
}

pub(super) fn replace(service: &str, slot: &str, bytes: &SecretBytes) -> Result<(), VaultError> {
    let mut name = name(service, slot);
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_slice().as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..CREDENTIALW::default()
    };
    // SAFETY: this input-only call reads the fields while the local name and bytes are still valid.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(last_error().unwrap_or(VaultError::Unavailable));
    }
    Ok(())
}

pub(super) fn remove(service: &str, slot: &str) -> Result<(), VaultError> {
    let name = name(service, slot);
    // SAFETY: name remains a valid NUL-terminated wide string throughout the call.
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        return last_error().map_or(Ok(()), Err);
    }
    Ok(())
}

fn name(service: &str, slot: &str) -> Vec<u16> {
    format!("{service}/{slot}")
        .encode_utf16()
        .chain([0])
        .collect()
}

fn missing_or_error() -> Result<Option<SecretBytes>, VaultError> {
    last_error().map_or(Ok(None), Err)
}

fn last_error() -> Option<VaultError> {
    match std::io::Error::last_os_error()
        .raw_os_error()
        .map(|code| code as u32)
    {
        Some(ERROR_NOT_FOUND) => None,
        Some(ERROR_ACCESS_DENIED | ERROR_CANCELLED) => Some(VaultError::Denied),
        _ => Some(VaultError::Unavailable),
    }
}

struct Item(NonNull<CREDENTIALW>);

impl Drop for Item {
    fn drop(&mut self) {
        // SAFETY: the allocation belongs to Item and has not previously been passed to CredFree.
        unsafe { CredFree(self.0.as_ptr().cast()) };
    }
}
