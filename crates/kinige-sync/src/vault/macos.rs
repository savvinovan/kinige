use super::{SecretBytes, VaultError, validate};
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};

pub(super) fn load(service: &str, slot: &str) -> Result<Option<SecretBytes>, VaultError> {
    match generic_password(options(service, slot)) {
        Ok(bytes) => validate(bytes).map(Some),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(classify(error.code())),
    }
}

pub(super) fn replace(service: &str, slot: &str, bytes: &SecretBytes) -> Result<(), VaultError> {
    set_generic_password_options(bytes.as_slice(), options(service, slot))
        .map_err(|error| classify(error.code()))
}

pub(super) fn remove(service: &str, slot: &str) -> Result<(), VaultError> {
    match delete_generic_password_options(options(service, slot)) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(classify(error.code())),
    }
}

fn options(service: &str, slot: &str) -> PasswordOptions {
    let mut item = PasswordOptions::new_generic_password(service, slot);
    item.set_access_synchronized(Some(false));
    item
}

const ITEM_NOT_FOUND: i32 = -25300;

fn classify(code: i32) -> VaultError {
    // The same Keychain refusal codes as the Telegram token path.
    match code {
        -128 | -25293 | -25308 | -25244 => VaultError::Denied,
        _ => VaultError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unavailable_keychain_is_distinct_from_a_refused_prompt() {
        assert_eq!(classify(-25291), VaultError::Unavailable);
        assert_eq!(classify(-128), VaultError::Denied);
        assert_eq!(classify(-25308), VaultError::Denied);
    }
}
