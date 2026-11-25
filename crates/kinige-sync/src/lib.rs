//! Client transport for a self-hosted Kinige server (ADR-0001 appendix §A.6). Cryptographic operations stay in
//! `kinige-crypto` and durable journal changes in `kinige-store`.

mod account;
mod blobs;
mod http;
mod runner;
mod vault;
mod wire;

pub use account::{
    AccountError, Accounts, OfflineSession, SavedAccount, SecretSlot, SecretVault, Session,
    VaultError, save_recovery_pdf,
};
pub use blobs::{BLOB_TRANSFER_CHUNK, BlobState, BlobStatus};
pub use http::{HttpError, Rejection, SyncHttp, Token};
pub use runner::{SyncCycle, SyncError, SyncRunner};
pub use vault::{NativeVault, claim_device_identity};
pub use wire::{Generation, PullResponse, PushOutcome, PushReceipt};
