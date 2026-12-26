"""Plan 054 SQL (worker/src/email_confirm/store.rs) on the production
migrations: single-use links and codes, the try limit, send counts, the
binding, and enrolment of registrations at events that have not ended."""

import sqlite3
import time
import unittest

from test_person_emails import plain_after

STORE_RS = "email_confirm/store.rs"


def sql(name):
    return plain_after(STORE_RS, f"pub const {name}: &str =")


# The real clock: the reminder trigger schedules against unixepoch(), so a
# fixed NOW turns "tomorrow's event" into a past one once that date passes.
NOW = int(time.time() * 1000)
HOUR = 3_600_000
DAY = 24 * HOUR
WEEK = 7 * DAY
WALLET = "AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mkn"
OTHER = "C6HDeZESxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"


class EmailConfirmSqlTests(unittest.TestCase):
    def setUp(self):
        from test_person_emails import WORKER

        self.db = sqlite3.connect(":memory:")
        for migration in sorted((WORKER / "migrations").glob("*.sql")):
            self.db.executescript(migration.read_text())

    def tearDown(self):
        self.db.close()

    def q(self, text, *args):
        return self.db.execute(text, args).fetchall()

    def add(self, cid, email="a@x.com", wallet=WALLET, link="L1", code="C1", at=NOW, event=""):
        self.q(sql("INSERT_SQL"), cid, email, wallet, event, link, code, at + WEEK, at + 30 * 60_000, at)

    # ── links ───────────────────────────────────────────────────────

    def test_a_link_confirms_once(self):
        self.add("1")
        self.assertEqual(self.q(sql("LINK_CONSUME_SQL"), "L1", NOW), [("a@x.com", WALLET)])
        self.assertEqual(self.q(sql("LINK_CONSUME_SQL"), "L1", NOW + 1), [])

    def test_an_expired_link_does_not_confirm(self):
        self.add("1")
        self.assertEqual(self.q(sql("LINK_CONSUME_SQL"), "L1", NOW + WEEK), [])

    def test_peek_shows_the_event_name_and_state(self):
        self.q(
            "INSERT INTO events (id, name, slug, status, event_start_ms, event_end_ms) "
            "VALUES ('e1', 'Shabu Lunch', 's', 'active', ?1, ?1)",
            NOW,
        )
        self.add("1", event="e1")
        self.assertEqual(self.q(sql("LINK_PEEK_SQL"), "L1"), [("a@x.com", WALLET, NOW + WEEK, 0, "Shabu Lunch")])
        self.q(sql("LINK_CONSUME_SQL"), "L1", NOW)
        self.assertEqual(self.q(sql("LINK_PEEK_SQL"), "L1")[0][3], NOW)

    # ── codes ───────────────────────────────────────────────────────

    def test_the_newest_open_code_is_checked(self):
        self.add("1", link="L1", code="C1", at=NOW - 10)
        self.add("2", link="L2", code="C2", at=NOW)
        self.assertEqual(self.q(sql("CODE_LATEST_SQL"), WALLET, "a@x.com")[0][:2], ("2", "C2"))
        self.assertEqual(self.q(sql("CODE_LATEST_SQL"), OTHER, "a@x.com"), [], "another wallet sees nothing")

    def test_five_misses_kill_the_code(self):
        self.add("1")
        for _ in range(5):
            self.q(sql("CODE_MISS_SQL"), "1")
        self.assertEqual(self.q(sql("CODE_CONSUME_SQL"), "1", NOW, 5), [])

    def test_a_code_confirms_once_and_expires(self):
        self.add("1")
        self.add("2", link="L2")
        self.assertEqual(self.q(sql("CODE_CONSUME_SQL"), "2", NOW + 30 * 60_000, 5), [], "expired")
        self.assertEqual(self.q(sql("CODE_CONSUME_SQL"), "1", NOW, 5), [("a@x.com", WALLET)])
        self.assertEqual(self.q(sql("CODE_CONSUME_SQL"), "1", NOW, 5), [])

    def test_confirming_spends_the_pairs_other_mails(self):
        self.add("1", link="L1")
        self.add("2", link="L2")
        self.add("3", link="L3", wallet=OTHER)
        self.q(sql("SUPERSEDE_SQL"), "a@x.com", WALLET, NOW)
        self.assertEqual(self.q(sql("LINK_CONSUME_SQL"), "L2", NOW), [])
        self.assertEqual(self.q(sql("LINK_CONSUME_SQL"), "L3", NOW), [("a@x.com", OTHER)])

    # ── counts ──────────────────────────────────────────────────────

    def test_counts(self):
        self.add("1", at=NOW - 2 * HOUR, link="L1")
        self.add("2", at=NOW - 10, link="L2")
        self.add("3", email="b@x.com", at=NOW - 10, link="L3")
        self.add("4", email="c@x.com", wallet=OTHER, at=NOW - 2 * DAY, link="L4")
        self.assertEqual(
            self.q(sql("COUNTS_SQL"), "a@x.com", WALLET, NOW - HOUR, NOW - DAY),
            [(1, 2, 3)],
        )

    # ── binding and enrolment ───────────────────────────────────────

    def test_bind_creates_then_replaces_the_verified_wallet(self):
        self.q(sql("BIND_SQL"), "A@x.com", WALLET)
        self.assertEqual(self.q(sql("LINKED_WALLET_SQL"), "a@x.com"), [(WALLET,)])
        self.assertEqual(
            self.q("SELECT wallet_email_issuer FROM developer_profiles WHERE email = 'a@x.com'"),
            [("email-confirm",)],
        )
        self.q(sql("BIND_SQL"), "a@x.com", OTHER)
        self.assertEqual(self.q(sql("LINKED_WALLET_SQL"), "a@x.com"), [(OTHER,)])

    def test_a_wallet_moves_to_the_newly_proven_email(self):
        self.q(sql("BIND_SQL"), "a@x.com", WALLET)
        self.q(sql("RELEASE_WALLET_SQL"), "b@x.com", WALLET)
        self.q(sql("BIND_SQL"), "b@x.com", WALLET)
        self.assertEqual(self.q(sql("LINKED_WALLET_SQL"), "a@x.com"), [])
        self.assertEqual(self.q(sql("LINKED_WALLET_SQL"), "b@x.com"), [(WALLET,)])

    def test_without_release_the_unique_index_refuses(self):
        self.q(sql("BIND_SQL"), "a@x.com", WALLET)
        with self.assertRaises(sqlite3.IntegrityError):
            self.q(sql("BIND_SQL"), "b@x.com", WALLET)

    def test_the_rebuild_keeps_rows_and_google_links(self):
        from test_person_emails import WORKER

        db = sqlite3.connect(":memory:")
        for migration in sorted((WORKER / "migrations").glob("*.sql")):
            if migration.name.startswith("0073"):
                db.execute(
                    "INSERT INTO developer_profiles (email, display_name, wallet_address, wallet_email_verified, "
                    "wallet_email_issuer, github_handle) VALUES ('g@x.com', 'G', ?1, 1, 'google', 'gh')",
                    (WALLET,),
                )
            db.executescript(migration.read_text())
        self.assertEqual(
            db.execute(
                "SELECT email, display_name, wallet_address, wallet_email_verified, wallet_email_issuer, github_handle "
                "FROM developer_profiles"
            ).fetchall(),
            [("g@x.com", "G", WALLET, 1, "google", "gh")],
        )
        names = {r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE tbl_name = 'developer_profiles' AND type = 'index'")}
        self.assertTrue({"idx_dev_profiles_verified_wallet", "idx_dev_profiles_consent"} <= names)
        db.close()

    def test_enrol_covers_only_events_not_ended(self):
        self.q(
            "INSERT INTO events (id, name, slug, status, event_start_ms, event_end_ms) VALUES "
            "('future', 'F', 'f', 'active', ?1, ?2), "
            "('past', 'P', 'p', 'active', ?3, ?4), "
            "('draft', 'D', 'd', 'draft', ?1, ?2)",
            NOW + DAY, NOW + DAY + HOUR, NOW - 2 * DAY, NOW - DAY,
        )
        for aid, ev in [("a1", "future"), ("a2", "past"), ("a3", "draft")]:
            self.q("INSERT INTO attendees (id, event_id, email, name) VALUES (?1, ?2, 'A@x.com', 'A')", aid, ev)
        self.q("INSERT INTO attendees (id, event_id, email, name) VALUES ('b1', 'future', 'b@x.com', 'B')")
        self.q(sql("ENROLL_SQL"), "a@x.com", NOW)
        self.assertEqual(self.q("SELECT attendee_id, event_id FROM notification_enrollments"), [("a1", "future")])
        kinds = sorted(k for (k,) in self.q("SELECT kind FROM notification_outbox"))
        self.assertEqual(kinds, ["registration", "reminder"], "the outbox triggers follow")
        self.q(sql("ENROLL_SQL"), "a@x.com", NOW)
        self.assertEqual(len(self.q("SELECT 1 FROM notification_enrollments")), 1, "idempotent")

    def test_fresh_is_this_wallets_recent_confirmation(self):
        self.add("1", link="L1")
        self.q(sql("LINK_CONSUME_SQL"), "L1", NOW)
        self.assertEqual(self.q(sql("FRESH_SQL"), WALLET, NOW - 15 * 60_000), [("a@x.com",)])
        self.assertEqual(self.q(sql("FRESH_SQL"), WALLET, NOW), [], "older than the window")
        self.assertEqual(self.q(sql("FRESH_SQL"), OTHER, NOW - 15 * 60_000), [], "another wallet")

    def test_purge(self):
        self.add("1", at=NOW - 31 * DAY, link="L1")
        self.add("2", at=NOW - 29 * DAY, link="L2")
        self.q(sql("PURGE_SQL"), NOW - 30 * DAY)
        self.assertEqual(self.q("SELECT id FROM email_confirmations"), [("2",)])


if __name__ == "__main__":
    unittest.main()
