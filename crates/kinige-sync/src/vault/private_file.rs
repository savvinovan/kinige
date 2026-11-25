use super::{MAX_SECRET, SecretBytes, VaultError, validate};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

pub(super) struct PrivateFile {
    directory: PathBuf,
}

impl PrivateFile {
    pub(super) fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub(super) fn read(&self) -> Result<Option<SecretBytes>, VaultError> {
        if !self.directory_is_private()? {
            return Ok(None);
        }
        let path = self.session_path();
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) if error.raw_os_error() == Some(libc::ELOOP) => {
                return Err(VaultError::Denied);
            }
            Err(error) => return Err(io_error(&error)),
        };
        let metadata = file.metadata().map_err(|error| io_error(&error))?;
        if !metadata.is_file() || metadata.permissions().mode() & 0o777 != 0o600 {
            return Err(VaultError::Denied);
        }
        let mut contents = Vec::with_capacity(MAX_SECRET + 1);
        let result = file.take(MAX_SECRET as u64 + 1).read_to_end(&mut contents);
        // Even a partially read value belongs to the zeroing type.
        if let Err(error) = result {
            drop(SecretBytes::new(contents));
            return Err(io_error(&error));
        }
        validate(contents).map(Some)
    }

    pub(super) fn replace(&self, bytes: &SecretBytes) -> Result<(), VaultError> {
        match DirBuilder::new().mode(0o700).create(&self.directory) {
            Ok(()) => {
                let parent = self.directory.parent().ok_or(VaultError::Unavailable)?;
                File::open(parent)
                    .and_then(|file| file.sync_all())
                    .map_err(|error| io_error(&error))?;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(&error)),
        }
        if !self.directory_is_private()? {
            return Err(VaultError::Unavailable);
        }
        let mut temporary =
            tempfile::NamedTempFile::new_in(&self.directory).map_err(|error| io_error(&error))?;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| io_error(&error))?;
        temporary
            .write_all(bytes.as_slice())
            .map_err(|error| io_error(&error))?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|error| io_error(&error))?;
        temporary
            .persist(self.session_path())
            .map_err(|error| io_error(&error.error))?;
        self.sync_directory()
    }

    pub(super) fn remove(&self) -> Result<(), VaultError> {
        if !self.directory_is_private()? {
            return Ok(());
        }
        match fs::remove_file(self.session_path()) {
            Ok(()) => self.sync_directory(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(&error)),
        }
    }

    fn session_path(&self) -> PathBuf {
        self.directory.join("session")
    }

    fn directory_is_private(&self) -> Result<bool, VaultError> {
        match fs::symlink_metadata(&self.directory) {
            Ok(metadata) if metadata.is_dir() && metadata.permissions().mode() & 0o777 == 0o700 => {
                Ok(true)
            }
            Ok(_) => Err(VaultError::Denied),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_error(&error)),
        }
    }

    fn sync_directory(&self) -> Result<(), VaultError> {
        File::open(&self.directory)
            .and_then(|file| file.sync_all())
            .map_err(|error| io_error(&error))
    }
}

fn io_error(error: &io::Error) -> VaultError {
    if error.kind() == io::ErrorKind::PermissionDenied {
        VaultError::Denied
    } else {
        VaultError::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_atomic_private_value_can_be_replaced_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let vault = PrivateFile::new(dir.path().join("vault"));
        assert!(vault.read().unwrap().is_none());
        vault.replace(&SecretBytes::new(vec![1; 16])).unwrap();
        assert_eq!(vault.read().unwrap().unwrap().as_slice(), &[1; 16]);
        assert_eq!(
            fs::metadata(vault.session_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        vault.replace(&SecretBytes::new(vec![4; 32])).unwrap();
        assert_eq!(vault.read().unwrap().unwrap().as_slice(), &[4; 32]);
        vault.remove().unwrap();
        vault.remove().unwrap();
        assert!(vault.read().unwrap().is_none());
    }

    #[test]
    fn an_insecure_file_or_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let vault = PrivateFile::new(dir.path().join("vault"));
        vault.replace(&SecretBytes::new(vec![1; 16])).unwrap();
        fs::set_permissions(vault.session_path(), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(vault.read(), Err(VaultError::Denied)));
        fs::remove_file(vault.session_path()).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside"), vault.session_path()).unwrap();
        assert!(matches!(vault.read(), Err(VaultError::Denied)));
    }
}
