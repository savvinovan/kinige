//! Client transport for a self-hosted Kinige server (ADR-0001 appendix §A.6). Cryptographic operations stay in
//! `kinige-crypto` and durable journal changes in `kinige-store`.

mod http;
mod wire;

pub use http::{HttpError, Rejection, SyncHttp, Token};
pub use wire::{Generation, PullResponse, PushOutcome, PushReceipt};
