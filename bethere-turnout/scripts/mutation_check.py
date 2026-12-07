#!/usr/bin/env python3
"""Prove each guard test can fail: remove one guard, rebuild, run its test.

A guard test that stays green with its guard removed proves nothing. For
every mutation below this script edits the program source in place, builds
the .so with Quasar, runs the named tests, and expects them to FAIL. The
original source is always restored (try/finally), then the clean program is
rebuilt so later test runs use it.

Builds SBPF v3 like scripts/test.sh and runs the SVM tests in svm-tests/.
Usage: python3 bethere-turnout/scripts/mutation_check.py   (exit 1 if a mutant survives)
"""
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
ENV = dict(os.environ)
ENV.pop("RUSTUP_TOOLCHAIN", None)
# Mutants are deliberately broken code; CI's RUSTFLAGS=-D warnings would turn
# a harmless warning in one (e.g. an unused Result) into a build failure and
# end the run for the wrong reason. The clean build is linted by test.sh/clippy.
ENV["RUSTFLAGS"] = ""
HOME = pathlib.Path.home()
PROG_TARGET = os.environ.get("TURNOUT_TARGET_DIR", str(HOME / ".cargo/target-turnout-v3"))
OUT = pathlib.Path(PROG_TARGET) / "deploy"
SVM_ENV = dict(ENV)
SVM_ENV["CARGO_TARGET_DIR"] = os.environ.get("TURNOUT_SVM_TARGET_DIR", str(HOME / ".cargo/target-turnout-svm"))
SVM_ENV["TURNOUT_SO"] = str(OUT / "bethere_turnout.so")
SVM_ENV["ESCROW_SO"] = str(HOME / ".cache/bethere-turnout/bethere_escrow.devnet.so")

# (name, file, original text, mutant text, test binary, test names)
MUTANTS = [
    ("deposit owner check", "src/instructions/resolve.rs",
     "let deposit = Account::<AttendeeDeposit>::from_account_view(view)?;",
     "let deposit = unsafe { Account::<AttendeeDeposit>::from_account_view_unchecked(view) };",
     "resolve_guards", ["deposit_owned_by_another_program_fails"]),
    ("deposit PDA re-derivation", "src/instructions/resolve.rs",
     ".map_err(|_| ProgramError::from(TurnoutError::WrongDepositAddress))?;",
     ".ok();",
     "resolve_guards", ["deposit_at_a_non_pda_address_fails"]),
    ("deposit event check", "src/instructions/resolve.rs",
     "if *deposit.event() != escrow_key {",
     "if false && *deposit.event() != escrow_key {",
     "resolve_guards", ["deposit_from_another_event_fails"]),
    ("ascending attendee order", "src/instructions/resolve.rs",
     "if attendee.as_ref() <= prev.as_ref() {",
     "if false && attendee.as_ref() <= prev.as_ref() {",
     "resolve_guards", ["duplicate_deposit_fails", "duplicate_across_chunks_fails", "unordered_deposits_fail"]),
    ("every depositor counted", "src/instructions/resolve.rs",
     "if count < expected {",
     "if false && count < expected {",
     "resolve_guards", ["missing_depositor_fails_one_shot", "missing_depositor_never_settles_in_chunks"]),
    ("market's escrow only", "src/instructions/resolve.rs",
     "constraints(*event_escrow.address() == *market.escrow()) @ TurnoutError::WrongEvent",
     "constraints(true) @ TurnoutError::WrongEvent",
     "resolve_guards", ["another_events_escrow_account_fails"]),
    ("resolve after event_end", "src/instructions/resolve.rs",
     "if now <= self.event_escrow.event_end() {",
     "if false && now <= self.event_escrow.event_end() {",
     "resolve_guards", ["resolve_before_event_end_fails"]),
    ("resolve window", "src/instructions/resolve.rs",
     "if now > self.market.resolve_deadline() {",
     "if false && now > self.market.resolve_deadline() {",
     "resolve_guards", ["resolve_after_the_window_fails"]),
    ("resolve only once", "src/instructions/resolve.rs",
     "        if MarketStatus::from_u8(self.market.status()) != Some(MarketStatus::Open) {\n            return Err(TurnoutError::MarketNotOpen.into());",
     "        if false {\n            return Err(TurnoutError::MarketNotOpen.into());",
     "resolve_guards", ["second_resolve_fails"]),
    ("bet before close", "src/instructions/bet.rs",
     "if now >= self.market.close_ts() {",
     "if false && now >= self.market.close_ts() {",
     "bet_guards", ["bet_at_or_after_close_fails"]),
    ("organizer cannot bet", "src/instructions/bet.rs",
     "if *self.bettor.address() == *self.event_escrow.organizer() {",
     "if false {",
     "bet_guards", ["organizer_wallet_cannot_bet"]),
    ("bet uses the market's escrow", "src/instructions/bet.rs",
     "constraints(*event_escrow.address() == *market.escrow()) @ TurnoutError::WrongEvent",
     "constraints(true) @ TurnoutError::WrongEvent",
     "bet_guards", ["bet_with_another_events_escrow_fails"]),
    ("claim once", "src/instructions/claim.rs",
     "if self.position.claimed() {",
     "if false {",
     "happy_path", ["one_shot_resolve_pays_winners_pro_rata"]),
    ("close before event_end", "src/instructions/create_market.rs",
     "if close_ts <= now || close_ts >= event_end {",
     "if false {",
     "bet_guards", ["create_market_rejects_bad_close_time_and_threshold"]),
]


def run(cmd, cwd, env=ENV):
    return subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)


def build():
    env = dict(ENV, CARGO_TARGET_DIR=PROG_TARGET)
    r = run(["cargo-build-sbf", "--arch", "v3", "--sbf-out-dir", str(OUT)], ROOT, env)
    if r.returncode != 0:
        sys.exit("quasar build failed:\n" + r.stdout[-2000:] + r.stderr[-2000:])


def main():
    # The devnet escrow dump must exist (scripts/test.sh fetches it).
    if not pathlib.Path(SVM_ENV["ESCROW_SO"]).is_file():
        sys.exit("run scripts/test.sh once first: it fetches the devnet escrow binary")
    survivors = []
    for name, rel, orig, mutant, binary, tests in MUTANTS:
        path = ROOT / rel
        src = path.read_text()
        if src.count(orig) != 1:
            sys.exit(f"[{name}] original text not found exactly once in {rel}")
        try:
            path.write_text(src.replace(orig, mutant))
            build()
            results = []
            for t in tests:
                r = run(["cargo", "test", "--locked", "--quiet", "--test", binary, t, "--", "--exact"],
                        ROOT / "svm-tests", SVM_ENV)
                results.append((t, r.returncode != 0))
        finally:
            path.write_text(src)
        for t, failed in results:
            verdict = "FAILS with guard removed (good)" if failed else "STILL PASSES (mutant survived)"
            print(f"{name:32} {binary}::{t:50} {verdict}")
            if not failed:
                survivors.append((name, t))
    r = run(["bash", str(ROOT / "scripts/test.sh"), "--quiet"], ROOT)
    print("clean rebuild, full suite:", "green" if r.returncode == 0 else "RED")
    if survivors or r.returncode != 0:
        sys.exit(1)


if __name__ == "__main__":
    main()
