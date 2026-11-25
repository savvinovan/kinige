use super::{CHUNK, FRAME, HEADER, PAD_BLOCK, stream, utils};
use crate::error::{BlobError, CryptoError};
use crate::secret::BlobKey;
use std::io::{self, Read, Write};

/// Total encrypted size for a file of the given length, including padding, frames, and header.
pub fn blob_ciphertext_size(byte_size: u64) -> Result<u64, CryptoError> {
    let padded = padded_size(byte_size)?;
    let framing = padded.div_ceil(CHUNK as u64) * FRAME as u64;
    padded
        .checked_add(framing + HEADER as u64)
        .ok_or(CryptoError::Blob(BlobError::Length))
}

/// Encrypts exactly `byte_size` bytes into a new secretstream. On failure, discard the partial output.
pub fn seal_blob_from(
    mut source: impl Read,
    mut destination: impl Write,
    byte_size: u64,
    key: &BlobKey,
) -> Result<(), CryptoError> {
    blob_ciphertext_size(byte_size)?;
    let key = stream::Key::from_bytes(key.as_bytes()).map_err(|_| CryptoError::Sodium)?;
    let (mut push, header) = stream::PushState::init_push(&key).map_err(|_| CryptoError::Sodium)?;
    write(&mut destination, &header)?;

    let mut remaining = byte_size;
    let mut plain = Wipe(vec![0; CHUNK]);
    while remaining >= CHUNK as u64 {
        source.read_exact(&mut plain.0).map_err(io_error)?;
        let ciphertext = push
            .push(&plain.0, None, stream::TAG_MESSAGE)
            .map_err(|_| CryptoError::Sodium)?;
        write(&mut destination, &ciphertext)?;
        remaining -= CHUNK as u64;
    }
    let tail = plain
        .0
        .get_mut(..remaining as usize)
        .ok_or(CryptoError::Blob(BlobError::Length))?;
    source.read_exact(tail).map_err(io_error)?;
    ensure_end(&mut source, BlobError::Length)?;
    let final_plain = Wipe(utils::pad(tail, PAD_BLOCK).map_err(|_| CryptoError::Sodium)?);
    let final_ciphertext = push
        .push(&final_plain.0, None, stream::TAG_FINAL)
        .map_err(|_| CryptoError::Sodium)?;
    write(&mut destination, &final_ciphertext)
}

/// Decrypts a blob with the length from authenticated attachment metadata.
///
/// The destination must be private staging. Only publish it after this returns success and the caller
/// verifies its SHA-256 against the attachment metadata.
pub fn open_blob_to(
    mut source: impl Read,
    mut destination: impl Write,
    byte_size: u64,
    key: &BlobKey,
) -> Result<(), CryptoError> {
    blob_ciphertext_size(byte_size)?;
    let mut header = [0; HEADER];
    read_ciphertext(&mut source, &mut header)?;
    let key = stream::Key::from_bytes(key.as_bytes()).map_err(|_| CryptoError::Sodium)?;
    let mut pull = stream::PullState::init_pull(&header, &key).map_err(|_| CryptoError::Sodium)?;
    let mut remaining = padded_size(byte_size)?;
    let mut ciphertext = vec![0; CHUNK + FRAME];

    while remaining > CHUNK as u64 {
        read_ciphertext(&mut source, &mut ciphertext)?;
        let (plain, tag) = decrypt(&mut pull, &ciphertext)?;
        if tag != stream::TAG_MESSAGE {
            return Err(CryptoError::Blob(BlobError::TrailingBytes));
        }
        write(&mut destination, &plain.0)?;
        remaining -= CHUNK as u64;
    }

    let last = ciphertext
        .get_mut(..remaining as usize + FRAME)
        .ok_or(CryptoError::Blob(BlobError::Length))?;
    read_ciphertext(&mut source, last)?;
    let (plain, tag) = decrypt(&mut pull, last)?;
    if tag != stream::TAG_FINAL {
        return Err(CryptoError::Blob(BlobError::MissingFinal));
    }
    ensure_end(&mut source, BlobError::TrailingBytes)?;
    let final_plain = Wipe(utils::unpad(&plain.0, PAD_BLOCK).map_err(|_| CryptoError::Padding)?);
    if final_plain.0.len() as u64 != byte_size % CHUNK as u64 {
        return Err(CryptoError::Blob(BlobError::Length));
    }
    write(&mut destination, &final_plain.0)
}

fn padded_size(byte_size: u64) -> Result<u64, CryptoError> {
    let padding = PAD_BLOCK as u64 - byte_size % PAD_BLOCK as u64;
    byte_size
        .checked_add(padding)
        .ok_or(CryptoError::Blob(BlobError::Length))
}

fn read_ciphertext(source: &mut impl Read, bytes: &mut [u8]) -> Result<(), CryptoError> {
    source.read_exact(bytes).map_err(|err| match err.kind() {
        io::ErrorKind::UnexpectedEof => CryptoError::Blob(BlobError::Truncated),
        _ => io_error(err),
    })
}

fn decrypt(pull: &mut stream::PullState, bytes: &[u8]) -> Result<(Wipe, u8), CryptoError> {
    let (plain, tag) = pull
        .pull(bytes, None)
        .map_err(|_| CryptoError::Blob(BlobError::Chunk))?;
    Ok((Wipe(plain), tag))
}

fn ensure_end(source: &mut impl Read, reason: BlobError) -> Result<(), CryptoError> {
    match source.read_exact(&mut [0]) {
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(()),
        Err(err) => Err(io_error(err)),
        Ok(()) => Err(CryptoError::Blob(reason)),
    }
}

fn write(destination: &mut impl Write, bytes: &[u8]) -> Result<(), CryptoError> {
    destination.write_all(bytes).map_err(io_error)
}

fn io_error(error: io::Error) -> CryptoError {
    CryptoError::BlobIo(error.kind())
}

struct Wipe(Vec<u8>);

impl Drop for Wipe {
    fn drop(&mut self) {
        utils::memzero(&mut self.0);
    }
}
