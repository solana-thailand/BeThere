"""The badge app's SQL (worker/src/badge/db.rs) on the production migrations:
single-use pairing codes, the replay claim, the per-event command counter,
unlink scoped to the person, and the tickets read."""

import sqlite3
import unittest

from test_person_emails import concat_after, plain_after

DB_RS = "badge/db.rs"


def plain(name):
    return plain_after(DB_RS, f"pub const {name}: &str =")


def concat(name):
    return concat_after(DB_RS, f"pub const {name}: &str =")


NOW = 1_797_600_000_000  # 2026-12-18
HOUR = 3_600_000


class BadgeSqlTests(unittest.TestCase):
    def setUp(self):
        from test_person_emails import WORKER

        self.db = sqlite3.connect(":memory:")
        for migration in sorted((WORKER / "migrations").glob("*.sql")):
            self.db.executescript(migration.read_text())

    def tearDown(self):
        self.db.close()

    def q(self, sql, *args):
        return self.db.execute(sql, args).fetchall()

    # ── pairing ─────────────────────────────────────────────────────

    def pair(self, code, badge, expires=NOW + 600_000):
        self.q(plain("PAIRING_PRUNE_SQL"), NOW, badge)
        self.q(plain("PAIRING_INSERT_SQL"), code, badge, "user-1", expires)

    def test_a_code_confirms_once(self):
        self.pair("AAAA-BBBB", "e1")
        self.assertEqual(self.q(plain("PAIRING_PEEK_SQL"), "AAAA-BBBB", NOW), [("e1", NOW + 600_000)])
        self.assertEqual(self.q(plain("PAIRING_CONSUME_SQL"), "AAAA-BBBB", NOW), [("e1", "user-1")])
        self.assertEqual(self.q(plain("PAIRING_CONSUME_SQL"), "AAAA-BBBB", NOW + 1), [])
        self.assertEqual(self.q(plain("PAIRING_PEEK_SQL"), "AAAA-BBBB", NOW + 1), [])

    def test_an_expired_code_does_not_confirm(self):
        self.pair("AAAA-BBBB", "e1", expires=NOW + 10)
        self.assertEqual(self.q(plain("PAIRING_CONSUME_SQL"), "AAAA-BBBB", NOW + 10), [])

    def test_a_new_code_replaces_the_badges_unused_one(self):
        self.pair("AAAA-BBBB", "e1")
        self.pair("CCCC-DDDD", "e1")
        self.pair("EEEE-FFFF", "e2")
        codes = [r[0] for r in self.q("SELECT code FROM badge_pairings ORDER BY code")]
        self.assertEqual(codes, ["CCCC-DDDD", "EEEE-FFFF"])

    # ── links ───────────────────────────────────────────────────────

    def link(self, badge, email, at=NOW):
        self.q(plain("LINK_UPSERT_SQL"), badge, email, "u", at)

    def test_relinking_moves_the_badge(self):
        self.link("e1", "a@x.com")
        self.link("e1", "b@x.com", NOW + 1)
        self.assertEqual(self.q(plain("LINK_EMAIL_SQL"), "e1"), [("b@x.com",)])

    def test_unlink_only_touches_your_own_badge(self):
        self.link("e1", "a@x.com")
        self.link("e2", "b@x.com")
        self.q(concat("UNLINK_SQL"), "a@x.com", "e2")
        self.assertEqual(self.q("SELECT COUNT(*) FROM badge_links"), [(2,)])
        self.q(concat("UNLINK_SQL"), "a@x.com", "e1")
        self.assertEqual(self.q("SELECT badge_id FROM badge_links"), [("e2",)])

    def test_linked_emails_see_and_unlink_the_badge(self):
        self.q("INSERT INTO person_emails (person_id, email, proof) VALUES ('p', 'a@x.com', 'google'), ('p', 'old@x.com', 'google')")
        self.link("e1", "old@x.com")
        self.assertEqual([r[0] for r in self.q(concat("MY_BADGES_SQL"), "a@x.com")], ["e1"])
        self.q(concat("UNLINK_SQL"), "a@x.com", "e1")
        self.assertEqual(self.q("SELECT COUNT(*) FROM badge_links"), [(0,)])

    def test_erasure_drops_only_that_persons_badges(self):
        self.link("e1", "a@x.com")
        self.link("e2", "b@x.com")
        self.q(plain("ERASE_SQL"), "a@x.com")
        self.assertEqual(self.q("SELECT badge_id FROM badge_links"), [("e2",)])

    # ── replay ──────────────────────────────────────────────────────

    def test_a_request_id_is_claimed_once(self):
        self.assertEqual(self.q(plain("REQUEST_CLAIM_SQL"), "r1", NOW), [("r1",)])
        self.assertEqual(self.q(plain("REQUEST_CLAIM_SQL"), "r1", NOW + 5), [])
        self.q(plain("REQUEST_PRUNE_SQL"), NOW + 1)
        self.assertEqual(self.q(plain("REQUEST_CLAIM_SQL"), "r1", NOW + 200_000), [("r1",)])

    # ── command seq ─────────────────────────────────────────────────

    def test_seq_counts_per_tag(self):
        seq = plain("SEQ_NEXT_SQL")
        self.assertEqual([self.q(seq, "shabu-1912")[0][0] for _ in range(3)], [1, 2, 3])
        self.assertEqual(self.q(seq, "other-tag"), [(1,)])

    # ── tickets ─────────────────────────────────────────────────────

    def event(self, eid, start, end=0, status="active"):
        self.q(
            "INSERT INTO events (id, name, slug, status, event_start_ms, event_end_ms, location) "
            "VALUES (?, ?, ?, ?, ?, ?, 'Samyan')",
            eid, eid.title(), eid, status, start, end,
        )

    def reg(self, aid, eid, email, approval="approved", pt="in_person"):
        self.q(
            "INSERT INTO attendees (id, event_id, email, name, approval_status, participation_type) "
            "VALUES (?, ?, ?, 'N', ?, ?)",
            aid, eid, email, approval, pt,
        )

    def test_tickets_are_approved_active_and_not_ended(self):
        self.event("lunch", NOW + 20 * HOUR, NOW + 22 * HOUR)
        self.event("running", NOW - HOUR, NOW + HOUR)
        self.event("over", NOW - 3 * HOUR, NOW - HOUR)
        self.event("no-end", NOW - 11 * HOUR)
        self.event("no-end-over", NOW - 13 * HOUR)
        self.event("draft", NOW + HOUR, status="draft")
        self.event("pending", NOW + HOUR)
        for eid in ["lunch", "running", "over", "no-end", "no-end-over", "draft"]:
            self.reg(f"a-{eid}", eid, "Me@X.com")
        self.reg("a-pending", "pending", "me@x.com", approval="pending")
        self.reg("someone", "lunch", "other@x.com")
        rows = self.q(concat("TICKETS_SQL"), "me@x.com", NOW)
        self.assertEqual([r[1] for r in rows], ["no-end", "running", "lunch"])
        self.assertEqual(rows[-1][0], "a-lunch")


if __name__ == "__main__":
    unittest.main()
