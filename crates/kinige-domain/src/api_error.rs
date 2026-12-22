//! A command error as the frontend receives it: a code; the text lives in the frontend (`error.<code>` in the translation files).

use serde::Serialize;
use ts_rs::TS;

/// Command error code; the text lives in the frontend (`error.<code>` in the translation files).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "ErrorCode.ts")]
pub enum ErrorCode {
    EmptyMessage,
    MessageTooLarge,
    ChatNotFound,
    StoreWriteFailed,
    StoreReadFailed,
    LinkNotAllowed,
    FolderPickFailed,
    /// The shortcut is not accepted: no modifier, reserved by the system, or written incorrectly.
    ShortcutInvalid,
    /// The shortcut is taken by another program or by the system.
    ShortcutTaken,
    /// The same shortcut is already assigned to another Kinige action.
    ShortcutDuplicate,
    /// The entry is not found (deleted permanently or the id is wrong).
    MessageNotFound,
    /// The entry is in the trash: moving to another chat is only for live entries, "Restore" first.
    MessageInTrash,
    /// The entry being replied to (slice 5) is not found: the id is wrong, it is in the trash, deleted permanently or in another chat.
    ReplyTargetNotFound,
    /// An entry with a group in an unsupported version: read-only (ADR-0001 §4).
    ReadOnly,
    /// Inbox cannot be renamed, archived or deleted.
    InboxProtected,
    /// The action is only for an entry in the trash (delete permanently).
    NotInTrash,
    /// The entry date does not exist.
    InvalidDate,
    /// The chat name is empty.
    ChatTitleEmpty,
    /// The chat name is longer than 128 characters.
    ChatTitleTooLong,
    /// The chat emoji is not accepted.
    ChatIconInvalid,
    /// There is no task item with this number in the text, or it is already in the needed state: the window showed stale text.
    TaskItemStale,
    /// The database is corrupt.
    DatabaseCorrupt,
    /// The database was created by a newer version of the app (§10.4): downgrade is not supported, Kinige must be updated.
    DatabaseTooNew,
    /// The backup before a database upgrade could not be completed.
    MigrationBackupFailed,
    SyncServerAddress,
    SyncOffline,
    SyncLoginRefused,
    SyncNewPasswordLength,
    SyncRecoveryWordsInvalid,
    SyncRecoveryWordsRequired,
    SyncRegistrationLoginTaken,
    SyncRegistrationIdTaken,
    SyncRateLimited,
    SyncWrongAccount,
    SyncKdfProfile,
    SyncCredentialPending,
    SyncRecoverySaveRequired,
    SyncRecoverySaveFailed,
    SyncCredentialsChanged,
    /// The backup is not found or cannot be opened.
    BackupNotFound,
    /// The Markdown copy folder could not be renamed (busy with another program, no permissions): the restore did not start,
    /// nothing was touched; close the folder and retry.
    MirrorFolderBusy,
    /// The chosen file is not a Telegram export (not JSON or someone else's JSON): nothing was written (slice 4).
    ImportNotTelegram,
    /// The chosen file could not be read.
    ImportFileUnreadable,
    /// The file is larger than the 1 GiB limit.
    ImportFileTooLarge,
    /// An import is already running: only one at a time.
    ImportInProgress,
    /// The parsed export was forgotten (the window was closed or another file was chosen): choose the file again.
    ImportSessionExpired,
    /// The database backup before the import was not taken: no entries were added.
    ImportBackupFailed,
    /// The action is not available on this platform: AI-agent access (MCP) on Windows until named pipes (slice 10a).
    Unsupported,
    /// The file is larger than 2 GiB (or a paste is larger than 64 MiB): nothing was written (slice 7).
    AttachmentTooLarge,
    /// The entry already has 10 attachments.
    AttachmentLimit,
    /// The file could not be read: it is gone, it is a folder, it changed while being copied or it is not allowed (slice 7).
    AttachmentUnreadable,
    /// There is not enough disk space: nothing was written.
    DiskFull,
    /// A draft attachment of this chat with this id does not exist (send, remove).
    AttachmentNotFound,
    /// The recording is shorter than one second: not saved (slice 7a).
    VoiceTooShort,
    /// The recording is longer than the recorder allows: not saved (slice 7a).
    VoiceTooLong,
    /// A folder was in a drop: it is skipped ("Folders are not attached"); the files of the same drop were attached.
    FoldersNotAttached,
    /// Something was dropped on the window but it carries no file and no image the app can use (text, a link, a file promise that
    /// was not kept): nothing was attached (KINIG-133).
    DropNotSupported,
    /// A name, a description or a spoiler flag broke a rule of slice 7b (a control or path character in the name, a name over 255
    /// bytes, a description over 1,024 characters, a spoiler on a file that is not an image): nothing was written.
    AttachmentDetailsInvalid,
    /// The reaction is not one emoji (slice 5a): nothing was written.
    ReactionInvalid,
    /// The entry has 10 live reactions, or has had 32 different emoji, so another emoji cannot be put on it (slice 5a).
    ReactionLimit,
    /// The sticker is not in the library or its file is gone (slice 5c).
    StickerNotFound,
    /// The library file is not a sticker any more (it fails the probe): it is never sent as a photo.
    StickerUnreadable,
    /// A sticker entry has no text and no details to edit, and is never appended to (slice 5c).
    StickerEntryReadOnly,
    /// The link is not a sticker pack link or a pack name.
    StickerPackLinkInvalid,
    /// No bot token is saved: the pack cannot be downloaded.
    StickerPackNoToken,
    /// Telegram has no pack with this name.
    StickerPackNotFound,
    /// Telegram did not accept the bot token.
    StickerPackTokenRefused,
    /// Telegram could not be reached (no network, a proxy, a TLS failure, a timeout).
    StickerPackUnreachable,
    /// Telegram asks to wait (HTTP 429); nothing is retried.
    StickerPackWait,
    /// The pack has only animated or video stickers.
    StickerPackOnlyAnimated,
    /// More than 200 stickers or 64 MiB: nothing was added.
    StickerPackTooLarge,
    /// Another pack is downloading: one job at a time.
    StickerPackBusy,
    /// Telegram answered something that is not a pack or a file.
    StickerPackBadResponse,
    /// The bot token is not of the form `<number>:<letters, digits, - and _>`.
    TelegramTokenInvalid,
    /// The OS secret store refused or is locked: the token is neither saved nor read (there is no file fallback).
    SecretStoreUnavailable,
    /// This system has no secret store in this slice (Windows, Linux; ADR-0021): a token cannot be saved, so a pack cannot be added by its
    /// link. The stickers of a Telegram export work everywhere.
    SecretStoreUnsupported,
    /// The OS asked for access to the saved token and it was dismissed or denied (macOS asks once after an update, ADR-0021): the job
    /// wrote nothing. The window asks the user to allow the request macOS shows and to try again.
    SecretStoreDenied,
    /// The pack download was cancelled: nothing was added. Not an error for the window, which just closes the progress.
    StickerPackCancelled,
    /// Checking for an app update failed (network, proxy, TLS, or invalid manifest).
    UpdateCheckFailed,
    /// Downloading, verifying, or installing an app update failed.
    UpdateInstallFailed,
    /// Full journal export failed (slice 16).
    ExportWriteFailed,
    /// Export folder format version is unsupported or manifest is missing.
    ExportFormatUnsupported,
    /// Export folder failed SHA-256 verification or contains invalid paths/records.
    ExportCorrupted,
    /// Restore mode requires an empty journal (no entries and no custom chats).
    ExportRestoreNotEmpty,
    /// Invalid tag name for rename/merge.
    TagInvalid,
    /// Link previews are disabled in Settings.
    LinkPreviewDisabled,
    /// OpenRouter API key format is invalid.
    OpenRouterKeyInvalid,
    /// No OpenRouter API key is saved in the secret store.
    OpenRouterKeyMissing,
    /// Semantic search is disabled in Settings.
    SemanticDisabled,
    /// Embedding request to OpenRouter failed (network, auth, or bad response).
    SemanticRequestFailed,
    /// OpenRouter returned HTTP 429 rate limit.
    SemanticRateLimited,
    /// A semantic index rebuild is already running.
    SemanticBusy,
    /// Note template fields are invalid (empty or malformed slug/title/body).
    TemplateInvalid,
    /// Maximum number of saved note templates (50) reached.
    TemplateLimit,
    Internal,
}

/// A command error as the frontend receives it: `{ "code": "store_write_failed" }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "ApiError.ts")]
pub struct ApiError {
    pub code: ErrorCode,
}

impl From<ErrorCode> for ApiError {
    fn from(code: ErrorCode) -> Self {
        ApiError { code }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_serializes_as_code_object() {
        assert_eq!(
            serde_json::to_string(&ApiError::from(ErrorCode::StoreWriteFailed)).unwrap(),
            r#"{"code":"store_write_failed"}"#
        );
        assert_eq!(
            serde_json::to_string(&ApiError::from(ErrorCode::LinkNotAllowed)).unwrap(),
            r#"{"code":"link_not_allowed"}"#
        );
    }
}
