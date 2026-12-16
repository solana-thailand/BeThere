//! Migration `0072_notification_refunded.sql` and the refund mail it queues,
//! executed against a real SQLite database built from the whole migration
//! chain.
//!
//! What it promises:
//! - marking a deposit refunded queues exactly one `refunded` row per attendee
//!   per event, and only for enrolled attendees;
//! - re-marking the same refund, other status changes and INSERTs (a restore or
//!   backfill) queue nothing;
//! - the rebuilt table keeps every row it had;
//! - the hourly bulk cancel (`notifications/sql/cancel.sql`) leaves a refund
//!   notice alone on a finished or cancelled event and for a cancelled
//!   registration, while it still retires a pre-event kind there.
//!
//! Runs `sqlite3` as a subprocess, like `claim_locks_backfill_migration.rs`: the
//! worker targets wasm32, so a C-linking SQLite crate is not worth it for one
//! host test. Without `sqlite3` on PATH only the static checks run.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const MIGRATION: &str = "0072_notification_refunded.sql";
const CANCEL_SQL: &str = include_str!("../src/notifications/sql/cancel.sql");

fn migrations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations")
}

fn migration_text() -> String {
    std::fs::read_to_string(migrations_dir().join(MIGRATION)).expect("read 0072")
}

fn sqlite3_available() -> bool {
    Command::new("sqlite3")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Run `sql` on `db` (via stdin) and return stdout; any SQLite error panics.
fn sqlite(db: &Path, sql: &str) -> String {
    let mut child = Command::new("sqlite3")
        .arg(db)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn sqlite3");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(sql.as_bytes())
        .expect("write sql");
    let out = child.wait_with_output().expect("sqlite3 output");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stderr.trim().is_empty(),
        "sqlite3 rejected the statement:\n{stderr}\n--- sql ---\n{sql}"
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn sorted_migrations() -> Vec<PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(migrations_dir())
        .expect("migrations dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    assert!(files.len() > 60, "expected the full migration chain");
    files
}

fn apply(db: &Path, files: &[PathBuf]) {
    for f in files {
        sqlite(db, &std::fs::read_to_string(f).expect("read migration"));
    }
}

fn fresh_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bethere_0072_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmpdir");
    dir
}

fn count(db: &Path, where_clause: &str) -> i64 {
    sqlite(
        db,
        &format!("SELECT count(*) FROM notification_outbox WHERE {where_clause};"),
    )
    .parse()
    .expect("count")
}

/// Two events (one live, one long over), three enrolled attendees and one
/// that never enrolled (a walk-in).
const SEED: &str = "
INSERT INTO events (id,name,slug,status,event_start_ms,event_end_ms,deposit_enabled)
VALUES ('live','Live','live','active',(unixepoch()+86400*3)*1000,(unixepoch()+86400*3+7200)*1000,1),
       ('past','Past','past','completed',(unixepoch()-86400*3)*1000,(unixepoch()-86400*3+7200)*1000,1);
INSERT INTO attendees (id,event_id,email,approval_status,deposit_status)
VALUES ('a1','live','a1@example.test','approved','verified'),
       ('a2','past','a2@example.test','approved','verified'),
       ('a3','past','a3@example.test','cancelled','verified'),
       ('w1','past','w1@example.test','approved','verified');
INSERT INTO notification_enrollments (attendee_id,event_id)
VALUES ('a1','live'),('a2','past'),('a3','past');
";

#[test]
fn the_migration_only_adds_the_kind_and_one_trigger() {
    let sql = migration_text();
    assert!(
        sql.contains("'survey','refunded'"),
        "CHECK must list refunded"
    );
    assert!(sql.contains(
        "CREATE TRIGGER notification_refunded AFTER UPDATE OF deposit_status ON attendees"
    ));
    assert!(
        !sql.contains("AFTER INSERT ON attendees"),
        "a restore or backfill INSERT must never queue refund mail"
    );
    // Every object dropped is recreated, or the rebuild silently loses one.
    for line in sql
        .lines()
        .filter(|l| l.starts_with("DROP TRIGGER IF EXISTS "))
    {
        let name = line
            .trim_start_matches("DROP TRIGGER IF EXISTS ")
            .trim_end_matches(';');
        assert!(
            sql.contains(&format!("CREATE TRIGGER {name} ")),
            "trigger {name} is dropped but not recreated"
        );
    }
    assert!(sql.contains("CREATE VIEW notification_inbox_visible AS"));
}

#[test]
fn the_rebuild_keeps_every_existing_row() {
    if !sqlite3_available() {
        eprintln!("sqlite3 not on PATH — skipping the executed half of this test");
        return;
    }
    let dir = fresh_dir("rows");
    let db = dir.join("t.db");
    let files = sorted_migrations();
    let (before, after): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().as_ref() < MIGRATION)
    });
    apply(&db, &before);
    sqlite(&db, SEED);
    let rows_before = count(&db, "1=1");
    assert!(
        rows_before >= 3,
        "seed should have queued registration mail"
    );
    apply(&db, &after);
    assert_eq!(count(&db, "1=1"), rows_before);
}

#[test]
fn a_refund_queues_one_notice_and_the_bulk_cancel_keeps_it() {
    if !sqlite3_available() {
        eprintln!("sqlite3 not on PATH — skipping the executed half of this test");
        return;
    }
    let dir = fresh_dir("refund");
    let db = dir.join("t.db");
    apply(&db, &sorted_migrations());
    sqlite(&db, SEED);

    // Not a refund: nothing queued.
    sqlite(
        &db,
        "UPDATE attendees SET deposit_status='pending' WHERE id='a1';",
    );
    assert_eq!(count(&db, "kind='refunded'"), 0);

    // The three refund writers all go through mark_refund's UPDATE.
    sqlite(
        &db,
        "UPDATE attendees SET deposit_status='refunded', refund_marked_at='2026-12-15T10:00:00Z' WHERE id IN ('a1','a2','a3','w1');",
    );
    assert_eq!(count(&db, "kind='refunded'"), 3, "w1 never enrolled");
    assert_eq!(count(&db, "kind='refunded' AND attendee_id='w1'"), 0);
    assert_eq!(
        count(
            &db,
            "kind='refunded' AND attendee_id='a2' AND version='2026-12-15T10:00:00Z'"
        ),
        1
    );

    // Re-marking the same refund (say, to attach the proof) mails nothing more.
    sqlite(
        &db,
        "UPDATE attendees SET deposit_status='refunded', refund_marked_at='2026-12-16T10:00:00Z' WHERE id='a2';",
    );
    // An undo and a second refund reuse the dedup key: still one row.
    sqlite(
        &db,
        "UPDATE attendees SET deposit_status='verified' WHERE id='a2';",
    );
    sqlite(
        &db,
        "UPDATE attendees SET deposit_status='refunded' WHERE id='a2';",
    );
    assert_eq!(count(&db, "kind='refunded' AND attendee_id='a2'"), 1);

    // A restored row arriving already refunded queues nothing.
    sqlite(
        &db,
        "INSERT INTO attendees (id,event_id,email,approval_status,deposit_status) VALUES ('r1','past','r1@example.test','approved','refunded');
         INSERT INTO notification_enrollments (attendee_id,event_id) VALUES ('r1','past');",
    );
    assert_eq!(count(&db, "kind='refunded' AND attendee_id='r1'"), 0);

    // The hourly bulk cancel: the refund notices for the finished event and
    // the cancelled registration survive; the finished event's registration
    // mail does not.
    sqlite(&db, "UPDATE events SET status='cancelled' WHERE id='live';");
    sqlite(&db, CANCEL_SQL);
    assert_eq!(
        count(&db, "kind='refunded' AND status='pending'"),
        3,
        "cancel.sql must not retire a refund notice"
    );
    assert_eq!(
        count(
            &db,
            "kind='registration' AND event_id='past' AND status='pending'"
        ),
        0,
        "cancel.sql still retires pre-event mail for a finished event"
    );
}
