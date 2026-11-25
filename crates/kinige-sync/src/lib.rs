//! Client transport for a self-hosted Kinige server (ADR-0001 appendix §A.6). Cryptographic operations stay in
//! `kinige-crypto` and durable journal changes in `kinige-store`.

mod account;
mod blobs;
mod http;
mod wire;

pub use account::{AccountError, Accounts, SecretSlot, SecretVault, Session, VaultError};
pub use blobs::{BLOB_TRANSFER_CHUNK, BlobState, BlobStatus};
pub use http::{HttpError, Rejection, SyncHttp, Token};
pub use wire::{Generation, PullResponse, PushOutcome, PushReceipt};
