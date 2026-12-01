use super::{PHASE, RETIRED, invalid};
use crate::error::{read_err, write_err};
use crate::hlc_state::{get_state, set_state};
use crate::{Store, StoreError};
use rusqlite::TransactionBehavior;

impl Store {
    /// Issue a device id for future writes when the native installation does not vouch for the old id.
    /// The sealed envelopes keep their original bytes so accepted operations can still be retried or echoed.
    pub fn reconcile_sync_device_identity(
        &self,
        native: Option<&str>,
    ) -> Result<String, StoreError> {
        let native = native.map(str::to_string);
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let current = get_state(&tx, "device_id")
                .map_err(write_err)?
                .filter(|id| kinige_domain::hlc::is_uuid_v4(id))
                .ok_or_else(|| invalid("invalid journal device id"))?;
            if native.as_deref() == Some(&current) {
                return Ok(current);
            }
            let fresh = uuid::Uuid::new_v4().to_string();
            set_state(&tx, "device_id", &fresh).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(fresh)
        })
    }

    /// Whether the desktop has started setting up sync for this journal and which account it already uses.
    pub fn sync_account(&self) -> Result<(bool, Option<String>), StoreError> {
        self.read(|conn| {
            let account = get_state(conn, "account_id").map_err(read_err)?;
            let configured = get_state(conn, "account_setup")
                .map_err(read_err)?
                .is_some();
            Ok((configured || account.is_some(), account))
        })
    }

    /// Check the credential vault at startup even if the app closed before first binding.
    pub fn mark_sync_setup_started(&self) -> Result<(), StoreError> {
        self.write(|conn| {
            let tx = conn.transaction().map_err(write_err)?;
            set_state(&tx, "account_setup", "1").map_err(write_err)?;
            tx.commit().map_err(write_err)
        })
    }

    /// Stops publication after a confirmed server deletion. Local records, files and queued bytes stay available.
    pub fn retire_deleted_sync(&self, account: &str) -> Result<(), StoreError> {
        let account = account.to_string();
        self.inner.writer.run_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            if get_state(&tx, "account_id").map_err(write_err)?.as_deref() != Some(&account) {
                return Err(invalid("the journal is linked to another account"));
            }
            set_state(&tx, RETIRED, &account).map_err(write_err)?;
            tx.execute("DELETE FROM sync_state WHERE key IN ('bound', ?1)", [PHASE])
                .map_err(write_err)?;
            // In-flight responses from the old session can no longer advance the cursor or apply a purge.
            set_state(&tx, "generation", "0").map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            *keys = None;
            Ok(())
        })?
    }
}
