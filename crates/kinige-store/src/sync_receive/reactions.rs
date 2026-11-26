//! Keep per-emoji candidates across pages. The visible record follows ordinary
//! group ordering until a pull reaches its head.
use super::*;
use kinige_domain::reactions::{GROUP, merge::union};

fn pending(tx: &Transaction<'_>, id: &str) -> Result<Option<Group>, StoreError> {
    tx.query_row(
        "SELECT h,raw FROM sync_reaction_merge WHERE message_id=?1",
        [id],
        |r| {
            Ok(Group {
                hlc: r.get(0)?,
                raw: r.get(1)?,
                sv: 1,
            })
        },
    )
    .optional()
    .map_err(write_err)
}

fn clear(tx: &Transaction<'_>, id: &str) -> Result<(), StoreError> {
    tx.execute("DELETE FROM sync_reaction_merge WHERE message_id=?1", [id])
        .map_err(write_err)?;
    Ok(())
}

pub(super) fn stage(
    tx: &Transaction<'_>,
    id: &str,
    winner: &Group,
    loser: &Group,
) -> Result<(), StoreError> {
    let mut candidate = union(winner, loser);
    if let Some(old) = pending(tx, id)? {
        candidate = candidate.and_then(|new| union(&new, &old));
    }
    match candidate.filter(|g| g.raw != winner.raw) {
        Some(g) => {
            tx.execute(
                "INSERT OR REPLACE INTO sync_reaction_merge(message_id,h,raw) VALUES(?1,?2,?3)",
                (id, g.hlc, g.raw),
            )
            .map_err(write_err)?;
            Ok(())
        }
        None => clear(tx, id),
    }
}

pub(super) fn finish(tx: &Transaction<'_>, keys: &SyncKeys, now: i64) -> Result<usize, StoreError> {
    let mut count = 0;
    loop {
        let id: Option<String> = tx
            .query_row(
                "SELECT message_id FROM sync_reaction_merge LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(write_err)?;
        let Some(id) = id else { break };
        let eligible:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM message m JOIN chat c ON c.id=m.chat_id WHERE m.id=?1 AND m.deleted_at IS NULL AND c.deleted_at IS NULL
        AND NOT EXISTS(SELECT 1 FROM quarantine q WHERE (q.entity='message' AND q.entity_id=m.id) OR (q.entity='chat' AND q.entity_id=c.id))
        AND NOT EXISTS(SELECT 1 FROM tombstone t WHERE (t.entity='message' AND t.id=m.id) OR (t.entity='chat' AND t.id=c.id)))",[&id],|r|r.get(0)).map_err(write_err)?;
        if eligible
            && let Some(mut record) = projection::load_record(tx, Entity::Message, &id)?
            && !record.is_read_only()
            && let Some(current) = record.get(GROUP)
            && let Some(old) = pending(tx, &id)?
            && let Some(mut group) = union(current, &old)
            && group.raw != current.raw
        {
            tx.execute_batch("SAVEPOINT reaction_write")
                .map_err(write_err)?;
            let stamp = crate::hlc_state::next_hlc(tx, now)?;
            if stamp <= group.hlc {
                tx.execute_batch("ROLLBACK TO reaction_write; RELEASE reaction_write")
                    .map_err(write_err)?;
                clear(tx, &id)?;
                continue;
            }
            group.hlc = stamp;
            record.set(GROUP, group);
            let write =
                projection::project(tx, Entity::Message, &id, &record, now).and_then(|()| {
                    crate::sync_outbox::enqueue_upsert(tx, Some(keys), Entity::Message, &id, now)
                        .map_err(ProjectionError::Store)
                });
            match write {
                Ok(()) => count += 1,
                Err(ProjectionError::Invalid | ProjectionError::Store(StoreError::TooLarge)) => {
                    tx.execute_batch("ROLLBACK TO reaction_write")
                        .map_err(write_err)?;
                }
                Err(ProjectionError::Store(error)) => return Err(error),
            }
            tx.execute_batch("RELEASE reaction_write")
                .map_err(write_err)?;
        }
        clear(tx, &id)?;
    }
    Ok(count)
}
