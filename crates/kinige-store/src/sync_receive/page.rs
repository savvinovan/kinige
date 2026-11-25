//! The transport fields the store must check before applying any part of a page (ADR-0001 §A.6).

use crate::StoreError;
use kinige_crypto::envelope::MAX_ENVELOPE;
use kinige_domain::hlc;

const PAGE_MAX_ITEMS: usize = 1000;
const PAGE_MAX_ENVELOPE_BYTES: usize = 8 * 1024 * 1024;

/// One reported item with unchanged envelope bytes. Routing values came from the server transport.
pub struct PulledEnvelope {
    pub seq: i64,
    pub entity: String,
    pub id: String,
    pub op: String,
    pub envelope: Vec<u8>,
}

pub struct PullPage {
    pub generation: u64,
    pub after: i64,
    pub next: i64,
    pub head: i64,
    pub epoch: i64,
    pub items: Vec<PulledEnvelope>,
}

/// Counts for the UI; no journal text or raw envelopes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PullReport {
    pub applied: usize,
    pub purged: usize,
    pub pending_unknown: usize,
    pub malformed: usize,
    /// How far the greatest authenticated stamp is ahead of the local clock, in milliseconds.
    pub clock_ahead_ms: u64,
    pub(super) clock_floor: Option<String>,
}

impl PullPage {
    pub(super) fn validate(&self) -> Result<(), StoreError> {
        let invalid = || StoreError::Write("invalid sync page layout".into());
        if self.after < 0
            || self.epoch < 0
            || self.head < 0
            || self.next < self.after
            || self.next > self.head.max(self.after)
            || self.items.len() > PAGE_MAX_ITEMS
        {
            return Err(invalid());
        }
        let mut previous = self.after;
        let mut bytes = 0usize;
        for item in &self.items {
            if previous >= item.seq
                || item.seq > self.next
                || item.seq > self.head
                || !hlc::is_uuid(&item.id)
                || !hlc::is_uuid(&item.op)
                || !valid_entity(&item.entity)
                || item.envelope.len() > MAX_ENVELOPE
                || bytes >= PAGE_MAX_ENVELOPE_BYTES
            {
                return Err(invalid());
            }
            previous = item.seq;
            bytes += item.envelope.len();
        }
        Ok(())
    }
}

fn valid_entity(entity: &str) -> bool {
    !entity.is_empty()
        && entity.len() <= 32
        && entity
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
