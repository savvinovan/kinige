use super::{SecretSlot, SecretVault, VaultError};
use kinige_crypto::secret::SecretBytes;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[derive(Default)]
pub(super) struct MemoryVault(Mutex<HashMap<SecretSlot, Vec<u8>>>);

impl SecretVault for MemoryVault {
    fn load(&self, slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&slot)
            .cloned()
            .map(SecretBytes::new))
    }

    fn replace(&self, slot: SecretSlot, bytes: &SecretBytes) -> Result<(), VaultError> {
        self.0
            .lock()
            .unwrap()
            .insert(slot, bytes.as_slice().to_vec());
        Ok(())
    }

    fn remove(&self, slot: SecretSlot) -> Result<(), VaultError> {
        self.0.lock().unwrap().remove(&slot);
        Ok(())
    }
}

pub(super) async fn read_request(conn: &mut TcpStream, expected: &str) -> Vec<u8> {
    request_with_token(conn, expected, None).await
}

pub(super) async fn request_with_token(
    conn: &mut TcpStream,
    expected: &str,
    expected_token: Option<&str>,
) -> Vec<u8> {
    let mut read = BufReader::new(conn);
    let mut line = String::new();
    read.read_line(&mut line).await.unwrap();
    assert_eq!(line, expected);
    let mut length = None;
    let mut auth = None;
    loop {
        line.clear();
        assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length: ") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
        if let Some(value) = line.strip_prefix("authorization: Bearer ") {
            auth = Some(value.trim().to_string());
        }
    }
    assert_eq!(auth.as_deref(), expected_token);
    let mut body = vec![0; length.unwrap()];
    read.read_exact(&mut body).await.unwrap();
    body
}

pub(super) async fn reply(conn: &mut TcpStream, body: &str) {
    reply_status(conn, "200 OK", body).await;
}

pub(super) async fn reply_status(conn: &mut TcpStream, status: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    conn.write_all(header.as_bytes()).await.unwrap();
    conn.write_all(body.as_bytes()).await.unwrap();
}
