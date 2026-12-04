-- 0069_venue_legal_name.sql
-- Some venues only let people into the building when their real full name is
-- on a list the organizer sends ahead (first use: Cinema Prompt, 12 Dec 2026).
-- Until now organizers copied the bank account name from the refund details,
-- which is wrong when someone pays from another person's account, missing for
-- waived guests, and a use of refund data people were never told about.
--
-- events.require_legal_name: 1 = in-person attendees must give their real
-- full name (as on their ID card). 0 (every existing event) = never asked.
--
-- attendee_legal_names: kept apart from `attendees` so the hot attendee
-- upserts stay untouched and the names can be read, exported and deleted on
-- their own. One row per attendee per event. Deleted with the event
-- (sql/event_purge.sql).
--
-- NOTE: NOT idempotent: ALTER TABLE ADD COLUMN fails if the column already
-- exists. Relies on the d1_migrations tracker to prevent re-execution.
ALTER TABLE events ADD COLUMN require_legal_name INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS attendee_legal_names (
    event_id    TEXT NOT NULL,
    attendee_id TEXT NOT NULL,
    legal_name  TEXT NOT NULL CHECK (length(legal_name) BETWEEN 3 AND 120),
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (event_id, attendee_id)
);
