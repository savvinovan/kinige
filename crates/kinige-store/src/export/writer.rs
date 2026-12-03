//! Full journal exporter (PRD §16): writes JSONL tables, monthly readable Markdown (excluding trash),
//! deduplicated attachment blobs, and `manifest.json` with SHA-256 digests of every file.

use super::{
    AttachmentDump, ChatDump, ExportCounts, ExportManifest, FILE_ATTACHMENTS, FILE_CHATS,
    FILE_MESSAGES, FILE_REVISIONS, MessageDump, RevisionDump, format_utc_iso, safe_ext, safe_slug,
    sha256_bytes, sha256_file, unique_export_dir,
};
use crate::error::read_err;
use crate::time::{journal_day_in, local_hhmm};
use crate::{Now, Store, StoreError};
use kinige_domain::{EXPORT_FORMAT_VERSION, ExportReport};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

impl Store {
    /// Exports the full journal into a new `kinige-export-YYYY-MM-DD/` directory inside `dest_dir` (PRD §16).
    pub fn export_journal(&self, dest_dir: &Path, now: &Now) -> Result<ExportReport, StoreError> {
        if !dest_dir.is_dir() {
            return Err(StoreError::ExportWriteFailed);
        }
        let date_str = journal_day_in(now.ms, &now.tz);
        let export_dir = unique_export_dir(dest_dir, &date_str)?;
        let attachments_dir = self.dirs();
        let exported_at = format_utc_iso(now.ms);

        let snapshot = self.read(|conn| {
            let tx = conn.unchecked_transaction().map_err(read_err)?;
            let chats = load_chats(&tx)?;
            let messages = load_messages(&tx)?;
            let attachments = load_attachments(&tx)?;
            let revisions = load_revisions(&tx)?;
            Ok((chats, messages, attachments, revisions))
        })?;

        let result = write_export_tree(&export_dir, &attachments_dir, &exported_at, snapshot);
        if result.is_err() {
            let _ = fs::remove_dir_all(&export_dir);
        }
        result
    }
}

type ExportSnapshot = (
    Vec<ChatDump>,
    Vec<MessageDump>,
    Vec<(AttachmentDump, Option<String>)>,
    Vec<RevisionDump>,
);

fn write_export_tree(
    export_dir: &Path,
    dirs: &crate::attachment::Dirs,
    exported_at: &str,
    (chats, messages, mut attachments_with_local, revisions): ExportSnapshot,
) -> Result<ExportReport, StoreError> {
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut missing_files = 0i64;
    let mut copied_blobs: HashSet<String> = HashSet::new();

    // 1. Copy deduplicated local attachment files into attachments/<sha256>.<ext>
    for (att, local_file_name) in &mut attachments_with_local {
        let Some(src_path) = local_file_name
            .as_deref()
            .and_then(|n| dirs.stored(n))
            .filter(|p| p.is_file())
        else {
            missing_files += 1;
            continue;
        };
        if !kinige_domain::attachment::is_hex64(&att.sha256) {
            missing_files += 1;
            continue;
        }
        let ext = safe_ext(&att.filename);
        let rel = format!("attachments/{}.{ext}", att.sha256);
        let dst = export_dir.join(&rel);
        if copied_blobs.insert(rel.clone()) {
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|_| StoreError::ExportWriteFailed)?;
            }
            fs::copy(&src_path, &dst).map_err(|_| StoreError::ExportWriteFailed)?;
            let hash = sha256_file(&dst).map_err(|_| StoreError::ExportWriteFailed)?;
            files.insert(rel.clone(), hash);
        }
        att.export_file = Some(rel);
    }

    let attachments: Vec<AttachmentDump> =
        attachments_with_local.into_iter().map(|(a, _)| a).collect();

    // 2. Write data/*.jsonl
    write_jsonl(export_dir, FILE_CHATS, &chats, &mut files)?;
    write_jsonl(export_dir, FILE_MESSAGES, &messages, &mut files)?;
    write_jsonl(export_dir, FILE_ATTACHMENTS, &attachments, &mut files)?;
    write_jsonl(export_dir, FILE_REVISIONS, &revisions, &mut files)?;

    // 3. Write readable monthly Markdown for live messages in live chats only (PRD §16: no trash!)
    write_monthly_markdown(export_dir, &chats, &messages, &attachments, &mut files)?;

    // 4. Write manifest.json with counters and SHA-256 of every file
    let trash_messages = messages.iter().filter(|m| m.deleted_at.is_some()).count() as i64;
    let live_messages = messages.len() as i64 - trash_messages;
    let counts = ExportCounts {
        chats: chats.len() as i64,
        messages: live_messages,
        trash_messages,
        attachments: attachments.len() as i64,
        revisions: revisions.len() as i64,
        missing_files,
    };
    let manifest = ExportManifest {
        format_version: EXPORT_FORMAT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: exported_at.to_string(),
        counts: counts.clone(),
        files,
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|_| StoreError::ExportWriteFailed)?;
    let mut mf = File::create(export_dir.join("manifest.json"))
        .map_err(|_| StoreError::ExportWriteFailed)?;
    mf.write_all(&manifest_bytes)
        .and_then(|()| mf.sync_all())
        .map_err(|_| StoreError::ExportWriteFailed)?;

    Ok(ExportReport {
        output_dir: export_dir.to_string_lossy().into_owned(),
        chats: counts.chats,
        messages: counts.messages,
        trash_messages: counts.trash_messages,
        attachments: counts.attachments,
        revisions: counts.revisions,
        missing_files: counts.missing_files,
    })
}

fn write_jsonl<T: serde::Serialize>(
    export_dir: &Path,
    rel: &str,
    rows: &[T],
    files: &mut BTreeMap<String, String>,
) -> Result<(), StoreError> {
    let mut buf = Vec::new();
    for row in rows {
        serde_json::to_writer(&mut buf, row).map_err(|_| StoreError::ExportWriteFailed)?;
        buf.push(b'\n');
    }
    write_tracked_file(export_dir, rel, &buf, files)
}

fn write_tracked_file(
    export_dir: &Path,
    rel: &str,
    bytes: &[u8],
    files: &mut BTreeMap<String, String>,
) -> Result<(), StoreError> {
    let dst = export_dir.join(rel);
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|_| StoreError::ExportWriteFailed)?;
    }
    let mut file = File::create(&dst).map_err(|_| StoreError::ExportWriteFailed)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| StoreError::ExportWriteFailed)?;
    files.insert(rel.to_string(), sha256_bytes(bytes));
    Ok(())
}

fn write_monthly_markdown(
    export_dir: &Path,
    chats: &[ChatDump],
    messages: &[MessageDump],
    attachments: &[AttachmentDump],
    files: &mut BTreeMap<String, String>,
) -> Result<(), StoreError> {
    let mut slugs: HashMap<&str, String> = HashMap::new();
    let mut used_slugs: HashSet<String> = HashSet::new();
    for chat in chats.iter().filter(|c| c.deleted_at.is_none()) {
        let base = safe_slug(&chat.title, &chat.id, chat.is_inbox);
        let mut unique = base.clone();
        let mut n = 2u32;
        while !used_slugs.insert(unique.clone()) {
            unique = format!("{base}-{n}");
            n += 1;
        }
        slugs.insert(chat.id.as_str(), unique);
    }

    let mut att_by_msg: HashMap<&str, Vec<&AttachmentDump>> = HashMap::new();
    for att in attachments.iter().filter(|a| a.deleted_at.is_none()) {
        att_by_msg
            .entry(att.message_id.as_str())
            .or_default()
            .push(att);
    }

    let mut grouped: BTreeMap<(String, String), Vec<&MessageDump>> = BTreeMap::new();
    for msg in messages.iter().filter(|m| m.deleted_at.is_none()) {
        let Some(slug) = slugs.get(msg.chat_id.as_str()) else {
            continue;
        };
        let month = msg.journal_date.get(..7).unwrap_or("unknown").to_string();
        grouped.entry((slug.clone(), month)).or_default().push(msg);
    }

    for ((slug, month), mut msgs) in grouped {
        msgs.sort_by(|a, b| {
            a.journal_date
                .cmp(&b.journal_date)
                .then(a.created_at.cmp(&b.created_at))
                .then(a.id.cmp(&b.id))
        });
        let mut out = format!("# {slug} — {month}\n");
        let mut current_day = "";
        for msg in msgs {
            if msg.journal_date != current_day {
                current_day = &msg.journal_date;
                out.push_str(&format!("\n## {current_day}\n"));
            }
            let hhmm = local_hhmm(msg.created_at, &msg.created_tz);
            out.push_str(&format!("\n### {hhmm}\n\n"));
            if !msg.body_md.is_empty() {
                out.push_str(&msg.body_md);
                out.push('\n');
            }
            if let Some(atts) = att_by_msg.get(msg.id.as_str()) {
                for att in atts {
                    let label = att.display_name.as_deref().unwrap_or(&att.filename);
                    if let Some(rel) = &att.export_file {
                        out.push_str(&format!("- [{label}](../../{rel})\n"));
                    } else {
                        out.push_str(&format!("- {label} (missing file)\n"));
                    }
                }
            }
        }
        let rel = format!("chats/{slug}/{month}.md");
        write_tracked_file(export_dir, &rel, out.as_bytes(), files)?;
    }
    Ok(())
}

fn load_chats(conn: &Connection) -> Result<Vec<ChatDump>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, title, icon, color, sort_key, is_inbox, ai_excluded, pinned_at, \
                    archived_at, created_at, updated_at, deleted_at, hlc_json, schema_version, groups_raw \
             FROM chat ORDER BY is_inbox DESC, sort_key ASC, id ASC",
        )
        .map_err(read_err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ChatDump {
                id: row.get(0)?,
                title: row.get(1)?,
                icon: row.get(2)?,
                color: row.get(3)?,
                sort_key: row.get(4)?,
                is_inbox: row.get::<_, i64>(5)? != 0,
                ai_excluded: row.get::<_, i64>(6)? != 0,
                pinned_at: row.get(7)?,
                archived_at: row.get(8)?,
                created_at: row.get(9)?,
                updated_at: row.get(10)?,
                deleted_at: row.get(11)?,
                hlc_json: row.get(12)?,
                schema_version: row.get(13)?,
                groups_raw: row.get(14)?,
            })
        })
        .map_err(read_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
}

fn load_messages(conn: &Connection) -> Result<Vec<MessageDump>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, chat_id, body_md, journal_date, created_at, created_tz, edited_at, \
                    is_task, task_done_at, favorite_at, pinned_at, reply_to_id, origin, ext_json, \
                    deleted_at, body_base, body_supersedes, placement_base, placement_supersedes, \
                    hlc_json, schema_version, groups_raw \
             FROM message ORDER BY created_at ASC, id ASC",
        )
        .map_err(read_err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(MessageDump {
                id: row.get(0)?,
                chat_id: row.get(1)?,
                body_md: row.get(2)?,
                journal_date: row.get(3)?,
                created_at: row.get(4)?,
                created_tz: row.get(5)?,
                edited_at: row.get(6)?,
                is_task: row.get::<_, i64>(7)? != 0,
                task_done_at: row.get(8)?,
                favorite_at: row.get(9)?,
                pinned_at: row.get(10)?,
                reply_to_id: row.get(11)?,
                origin: row.get(12)?,
                ext_json: row.get(13)?,
                deleted_at: row.get(14)?,
                body_base: row.get(15)?,
                body_supersedes: row.get(16)?,
                placement_base: row.get(17)?,
                placement_supersedes: row.get(18)?,
                hlc_json: row.get(19)?,
                schema_version: row.get(20)?,
                groups_raw: row.get(21)?,
            })
        })
        .map_err(read_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
}

fn load_attachments(
    conn: &Connection,
) -> Result<Vec<(AttachmentDump, Option<String>)>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT a.id, a.message_id, a.kind, a.sort_index, a.sha256, a.filename, a.mime, \
                    a.byte_size, a.width, a.height, a.duration_ms, a.display_name, a.description, \
                    a.spoiler, a.sticker, a.sticker_emoji, a.deleted_at, \
                    CASE WHEN l.state = 'local' THEN l.file_name ELSE NULL END \
             FROM attachment a LEFT JOIN attachment_local l ON l.attachment_id = a.id \
             ORDER BY a.message_id ASC, a.sort_index ASC, a.id ASC",
        )
        .map_err(read_err)?;
    let rows = stmt
        .query_map([], |row| {
            let width: Option<i64> = row.get(8)?;
            let height: Option<i64> = row.get(9)?;
            let dump = AttachmentDump {
                id: row.get(0)?,
                message_id: row.get(1)?,
                kind: row.get(2)?,
                sort_index: u32::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                sha256: row.get(4)?,
                filename: row.get(5)?,
                mime: row.get(6)?,
                byte_size: row.get(7)?,
                width: width.and_then(|v| u32::try_from(v).ok()),
                height: height.and_then(|v| u32::try_from(v).ok()),
                duration_ms: row.get(10)?,
                display_name: row.get(11)?,
                description: row.get(12)?,
                spoiler: row.get::<_, i64>(13)? != 0,
                sticker: row.get::<_, i64>(14)? != 0,
                sticker_emoji: row.get(15)?,
                deleted_at: row.get(16)?,
                export_file: None,
            };
            let local_file: Option<String> = row.get(17)?;
            Ok((dump, local_file))
        })
        .map_err(read_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
}

fn load_revisions(conn: &Connection) -> Result<Vec<RevisionDump>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, message_id, snapshot_json, saved_at, reason, hlc_json, schema_version, groups_raw \
             FROM message_revision ORDER BY saved_at ASC, id ASC",
        )
        .map_err(read_err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(RevisionDump {
                id: row.get(0)?,
                message_id: row.get(1)?,
                snapshot_json: row.get(2)?,
                saved_at: row.get(3)?,
                reason: row.get(4)?,
                hlc_json: row.get(5)?,
                schema_version: row.get(6)?,
                groups_raw: row.get(7)?,
            })
        })
        .map_err(read_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
}
