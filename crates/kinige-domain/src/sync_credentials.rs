//! Main-window data for registration, password changes and account recovery.

use crate::sync_ui::SyncView;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "PendingCredentialStage.ts")]
pub enum PendingCredentialStage {
    RegisterUnsaved,
    RegisterSaved,
    RegisterLoginTaken,
    RegisterIdTaken,
    RecoverUnsaved,
    RecoverSaved,
    RecoverSent,
    ChangePassword,
    Reissue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "PendingCredentialView.ts")]
pub struct PendingCredentialView {
    pub stage: PendingCredentialStage,
    pub server: String,
    pub login: Option<String>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "CredentialOptions.ts")]
pub struct CredentialOptions {
    pub min_password_chars: u16,
    pub pending: Option<PendingCredentialView>,
}

#[derive(Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[ts(export, export_to = "CredentialAction.ts")]
pub enum CredentialAction {
    PrepareRegistration {
        server: String,
        login: String,
        password: String,
    },
    PrepareRecovery {
        server: String,
        login: String,
        old_words: String,
        password: String,
    },
    SaveKit,
    ConfirmKit {
        old_words: Option<String>,
    },
    DiscardUnsavedKit,
    DiscardPendingKit,
    RenameRegistration {
        login: String,
    },
    ReplaceRegistrationId {
        password: String,
        words: String,
    },
    ChangePassword {
        current_password: String,
        new_password: String,
        revoke_others: bool,
    },
    SettlePasswordChange {
        password: String,
        previous: bool,
    },
    SettleRecovery {
        password: String,
    },
}

#[derive(Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "CredentialResult.ts")]
pub enum CredentialResult {
    Prepared { phrase: String },
    KitSave { saved: bool },
    Finished { view: SyncView },
    Updated,
}
