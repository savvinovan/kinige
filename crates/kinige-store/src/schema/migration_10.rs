/// Migration 10 (slice 5a, appendix ADR-0001 §C.9): the derived tables of reactions. `CREATE TABLE` only; no row of a synced table changes
/// and nothing synced changes shape. Both tables are local, derived from the `reactions` group by one function
/// (`kinige_domain::reactions::shown`) and rebuilt from the groups when `app_setting.reaction_rules_version` differs.
/// - `message_reaction` -- one row per live reaction the reader lets through (valid emoji, a time and a zone): `key` is the comparison key,
///   `emoji` the form the picker gave. The primary key `(message_id, key)` is the lookup by message the feed's join uses;
/// - `message_reaction_keys` -- what the first table cannot say once reactions are removed or hidden: `keys` is a JSON array of the comparison
///   keys of the items whose emoji is a valid emoji sequence, removal markers included, in key order (which emoji a full entry can still
///   take; the text of an item that is not an emoji is never stored here); `item_count` is how many items the group holds and `live_count`
///   how many of them are live, whatever they look like (what the 32-key and the 10-live caps count; the interface counts the same, so it never allows what the store refuses).
///   A row exists for a message whose group is well-formed and not empty.
pub(crate) const MIGRATION_10: &str = "
CREATE TABLE message_reaction (
  message_id TEXT NOT NULL,
  key TEXT NOT NULL,
  emoji TEXT NOT NULL,
  put_at INTEGER NOT NULL,
  put_tz TEXT NOT NULL,
  PRIMARY KEY (message_id, key)
) WITHOUT ROWID;

CREATE TABLE message_reaction_keys (
  message_id TEXT PRIMARY KEY,
  keys TEXT NOT NULL,
  item_count INTEGER NOT NULL,
  live_count INTEGER NOT NULL
) WITHOUT ROWID;
";
