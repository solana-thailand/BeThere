"""Same wallet, other email (2026-12-14 lunch): one person registered and paid
under a forgotten Google account, then registered again with their usual one.
The worker's real SQL (db/deposit_statuses.rs) on the production migrations."""

import sqlite3
import unittest

from test_person_emails import WORKER, plain_after

SQL = plain_after("db/deposit_statuses.rs", "pub const SAME_WALLET_OTHER_EMAIL_SQL")
EVENT, OTHER_EVENT = "lunch", "other"
W1, W2 = "As4h3RwalletOne", "B5GywalletTwo"


class SameWalletDedupTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        for migration in sorted((WORKER / "migrations").glob("*.sql")):
            self.db.executescript(migration.read_text())

    def tearDown(self):
        self.db.close()

    def paid(self, attendee_id, email, wallet, event=EVENT, rejected=0):
        self.db.execute(
            "INSERT INTO attendees (id, event_id, email, name) VALUES (?, ?, ?, ?)",
            (attendee_id, event, email, email.split("@")[0]),
        )
        self.db.execute(
            "INSERT INTO deposit_statuses (attendee_id, event_id, method, amount, currency, "
            "verified, deposited_at, wallet_address, rejected) "
            "VALUES (?, ?, 'usdc', 1000000, 'USDC', 1, '2026-12-14T06:10:40Z', ?, ?)",
            (attendee_id, event, wallet, rejected),
        )

    def profile(self, email, wallet):
        self.db.execute(
            "INSERT INTO developer_profiles (email, wallet_address) VALUES (?, ?)",
            (email, wallet),
        )

    def other(self, email, session_wallet="", proven_email="", event=EVENT):
        row = self.db.execute(SQL, (event, email, session_wallet, proven_email)).fetchone()
        return row[0] if row else None

    def test_profile_wallet_finds_the_paid_seat_under_the_other_email(self):
        self.paid("a1", "forgotten@x.example", W1)
        self.profile("usual@x.example", W1)
        self.assertEqual(
            self.other("usual@x.example", proven_email="usual@x.example"),
            "forgotten@x.example",
        )

    def test_session_wallet_finds_it_too(self):
        self.paid("a1", "forgotten@x.example", W1)
        self.assertEqual(self.other("typed@x.example", session_wallet=W1), "forgotten@x.example")

    def test_unproven_email_does_not_use_its_profile_wallet(self):
        self.paid("a1", "forgotten@x.example", W1)
        self.profile("usual@x.example", W1)
        self.assertIsNone(self.other("usual@x.example"))

    def test_own_row_other_wallet_other_event_and_rejected_do_not_count(self):
        self.paid("a1", "usual@x.example", W1)
        self.paid("a2", "someone@x.example", W2)
        self.paid("a3", "elsewhere@x.example", W1, event=OTHER_EVENT)
        self.paid("a4", "rejected@x.example", W1, rejected=1)
        self.profile("usual@x.example", W1)
        self.assertIsNone(
            self.other("USUAL@x.example", session_wallet=W1, proven_email="usual@x.example")
        )

    def test_empty_wallets_never_match(self):
        self.paid("a1", "nowallet@x.example", "")
        self.profile("usual@x.example", "")
        self.assertIsNone(self.other("usual@x.example", proven_email="usual@x.example"))


if __name__ == "__main__":
    unittest.main()
