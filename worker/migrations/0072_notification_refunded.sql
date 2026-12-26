-- 0072_notification_refunded.sql — mail when a deposit is refunded
--
-- Adds the `refunded` notification kind: one mail per attendee per event when
-- their deposit is marked refunded. The only writers of
-- attendees.deposit_status = 'refunded' are the THB refund handlers (single,
-- batch, manual) via `db::attendees::mark_refund`; the sheet upsert ranks
-- 'refunded' below every known status, so a sync can never fire this trigger.
-- USDC escrow refunds are signed by the attendee on chain and write nothing to
-- D1, so they do not mail (yet).
--
-- Trigger on UPDATE only: a restore or backfill INSERT of attendee rows must not
-- queue refund mail for refunds that happened long ago.
--
-- SQLite cannot alter a CHECK constraint, so the table is rebuilt as in 0035.
-- Every view and trigger that names `notification_outbox` is dropped first and
-- recreated below exactly as the migration chain left it (0035, 0038, 0051),
-- dumped from a database built from 0001..0071 rather than retyped.

DROP VIEW IF EXISTS notification_inbox_visible;
DROP TRIGGER IF EXISTS notification_attendee_delete;
DROP TRIGGER IF EXISTS notification_attendee_email;
DROP TRIGGER IF EXISTS notification_deposit_insert;
DROP TRIGGER IF EXISTS notification_deposit_update;
DROP TRIGGER IF EXISTS notification_event_delete;
DROP TRIGGER IF EXISTS notification_post_event_survey;
DROP TRIGGER IF EXISTS notification_registration;
DROP TRIGGER IF EXISTS notification_reschedule;

CREATE TABLE notification_outbox_v2 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    dedup_key TEXT NOT NULL UNIQUE,
    event_id TEXT NOT NULL,
    attendee_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('registration','reminder','deposit_confirmed','deposit_rejected','survey','refunded')),
    version TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','sending','accepted','failed','uncertain','cancelled')),
    attempts INTEGER NOT NULL DEFAULT 0,
    due_at INTEGER NOT NULL,
    attempted_at INTEGER,
    message_id TEXT,
    error_code TEXT,
    read_at INTEGER,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
INSERT INTO notification_outbox_v2
    (id,dedup_key,event_id,attendee_id,kind,version,status,attempts,due_at,attempted_at,message_id,error_code,read_at,created_at)
SELECT id,dedup_key,event_id,attendee_id,kind,version,status,attempts,due_at,attempted_at,message_id,error_code,read_at,created_at
FROM notification_outbox;
DROP TABLE notification_outbox;
ALTER TABLE notification_outbox_v2 RENAME TO notification_outbox;

CREATE INDEX notification_attendee ON notification_outbox(attendee_id, event_id);
CREATE INDEX notification_due ON notification_outbox(status, due_at);
CREATE INDEX notification_event ON notification_outbox(event_id, id);
CREATE INDEX notification_inflight ON notification_outbox(attempted_at) WHERE status='sending';
CREATE INDEX notification_unread ON notification_outbox(attendee_id, read_at, due_at) WHERE read_at IS NULL AND status<>'cancelled';

-- Unchanged.
CREATE TRIGGER notification_attendee_delete AFTER DELETE ON attendees BEGIN
    DELETE FROM notification_outbox WHERE attendee_id=OLD.id AND event_id=OLD.event_id;
    DELETE FROM notification_enrollments WHERE attendee_id=OLD.id;
END;
CREATE TRIGGER notification_attendee_email AFTER UPDATE OF email ON attendees WHEN NEW.email IS NOT OLD.email BEGIN
    DELETE FROM notification_outbox WHERE attendee_id=OLD.id AND event_id=OLD.event_id;
    DELETE FROM notification_enrollments WHERE attendee_id=OLD.id;
END;
CREATE TRIGGER notification_deposit_insert AFTER INSERT ON deposit_statuses
WHEN (NEW.verified=1 OR NEW.rejected=1)
BEGIN
    INSERT OR IGNORE INTO notification_outbox(dedup_key,event_id,attendee_id,kind,version,due_at)
    SELECT json_array(NEW.event_id,NEW.attendee_id,CASE WHEN NEW.rejected=1 THEN 'deposit_rejected' ELSE 'deposit_confirmed' END,NEW.deposited_at),
        NEW.event_id,NEW.attendee_id,CASE WHEN NEW.rejected=1 THEN 'deposit_rejected' ELSE 'deposit_confirmed' END,NEW.deposited_at,unixepoch()
    FROM notification_enrollments WHERE attendee_id=NEW.attendee_id AND event_id=NEW.event_id;
END;
CREATE TRIGGER notification_deposit_update AFTER UPDATE ON deposit_statuses
WHEN (NEW.verified=1 OR NEW.rejected=1) AND (NEW.verified IS NOT OLD.verified OR NEW.rejected IS NOT OLD.rejected OR NEW.deposited_at IS NOT OLD.deposited_at)
BEGIN
    INSERT OR IGNORE INTO notification_outbox(dedup_key,event_id,attendee_id,kind,version,due_at)
    SELECT json_array(NEW.event_id,NEW.attendee_id,CASE WHEN NEW.rejected=1 THEN 'deposit_rejected' ELSE 'deposit_confirmed' END,NEW.deposited_at),
        NEW.event_id,NEW.attendee_id,CASE WHEN NEW.rejected=1 THEN 'deposit_rejected' ELSE 'deposit_confirmed' END,NEW.deposited_at,unixepoch()
    FROM notification_enrollments WHERE attendee_id=NEW.attendee_id AND event_id=NEW.event_id;
END;
CREATE TRIGGER notification_event_delete AFTER DELETE ON events BEGIN
    DELETE FROM notification_outbox WHERE event_id=OLD.id;
    DELETE FROM notification_enrollments WHERE event_id=OLD.id;
END;
CREATE TRIGGER notification_post_event_survey AFTER UPDATE OF post_event_registration_open ON events
WHEN NEW.post_event_registration_open=1 AND COALESCE(OLD.post_event_registration_open,0)<>1
BEGIN
    INSERT OR IGNORE INTO notification_outbox(dedup_key,event_id,attendee_id,kind,due_at)
    SELECT json_array('*',lower(a.email),'survey'),NEW.id,ne.attendee_id,'survey',unixepoch()
    FROM notification_enrollments ne
    JOIN attendees a ON a.id=ne.attendee_id AND a.event_id=ne.event_id
    WHERE ne.event_id=NEW.id AND a.approval_status<>'pending_approval'
      AND (a.participation_type='online'
           OR (a.checked_in_at IS NOT NULL AND a.checked_in_at<>''));
END;
CREATE TRIGGER notification_registration AFTER INSERT ON notification_enrollments BEGIN
    INSERT INTO notification_outbox(dedup_key,event_id,attendee_id,kind,due_at)
    VALUES(json_array(NEW.event_id,NEW.attendee_id,'registration'),NEW.event_id,NEW.attendee_id,'registration',unixepoch());
    INSERT INTO notification_outbox(dedup_key,event_id,attendee_id,kind,due_at)
    SELECT json_array(NEW.event_id,NEW.attendee_id,'reminder'),NEW.event_id,NEW.attendee_id,'reminder',
           MAX(unixepoch(),event_start_ms/1000-86400)
    FROM events WHERE id=NEW.event_id AND event_start_ms>unixepoch()*1000 AND time_tba=0;
END;
CREATE TRIGGER notification_reschedule AFTER UPDATE OF event_start_ms,time_tba ON events
WHEN NEW.event_start_ms IS NOT OLD.event_start_ms OR NEW.time_tba IS NOT OLD.time_tba
BEGIN
    UPDATE notification_outbox SET due_at=MAX(unixepoch(),NEW.event_start_ms/1000-86400)
    WHERE event_id=NEW.id AND kind='reminder' AND status='pending';
    INSERT INTO notification_outbox(dedup_key,event_id,attendee_id,kind,due_at)
    SELECT json_array(NEW.id,ne.attendee_id,'reminder'),NEW.id,ne.attendee_id,'reminder',MAX(unixepoch(),NEW.event_start_ms/1000-86400)
    FROM notification_enrollments ne
    WHERE ne.event_id=NEW.id AND NEW.time_tba=0 AND NEW.event_start_ms>unixepoch()*1000
      AND NOT EXISTS (SELECT 1 FROM notification_outbox o
                      WHERE o.dedup_key=json_array(NEW.id,ne.attendee_id,'reminder'));
END;

-- New: the deposit was refunded. `version` carries refund_marked_at so the
-- dispatcher can tell this refund from a later correction; the dedup key is per
-- attendee per event, so re-marking a refund never mails twice.
CREATE TRIGGER notification_refunded AFTER UPDATE OF deposit_status ON attendees
WHEN NEW.deposit_status='refunded' AND OLD.deposit_status IS NOT 'refunded'
BEGIN
    INSERT OR IGNORE INTO notification_outbox(dedup_key,event_id,attendee_id,kind,version,due_at)
    SELECT json_array(NEW.event_id,NEW.id,'refunded'),NEW.event_id,NEW.id,'refunded',COALESCE(NEW.refund_marked_at,''),unixepoch()
    FROM notification_enrollments WHERE attendee_id=NEW.id AND event_id=NEW.event_id;
END;

-- Unchanged.
CREATE VIEW notification_inbox_visible AS
SELECT n.id,n.kind,n.due_at,n.read_at,n.event_id,n.attendee_id,
       e.name AS event_name,e.slug,e.deposit_enabled,
       a.email,a.participation_type,a.deposit_status,
       COALESCE(d.verified,0) AS deposit_verified,
       COALESCE(d.rejected,0) AS deposit_rejected
FROM notification_outbox n
JOIN notification_enrollments ne ON ne.attendee_id=n.attendee_id AND ne.event_id=n.event_id
JOIN attendees a ON a.id=n.attendee_id AND a.event_id=n.event_id
JOIN events e ON e.id=n.event_id
LEFT JOIN deposit_statuses d ON d.attendee_id=n.attendee_id AND d.event_id=n.event_id
WHERE a.approval_status<>'pending_approval' AND n.due_at<=unixepoch()
  AND n.status<>'cancelled' AND e.status<>'cancelled'
  AND (n.kind<>'reminder' OR (
    e.status='active' AND e.time_tba=0 AND e.event_start_ms>unixepoch()*1000
    AND (a.checked_in_at IS NULL OR a.checked_in_at='')
  ))
  AND (n.kind<>'survey' OR (
    e.post_event_registration_open=1
    AND (e.post_event_registration_until_ms IS NULL OR e.post_event_registration_until_ms>unixepoch()*1000)
    AND (a.participation_type='online'
         OR (a.checked_in_at IS NOT NULL AND a.checked_in_at<>''))
  ));
