#!/usr/bin/env python3
"""Prove the escrow's guards are tested: remove each one, rebuild, run the suite.

A guard whose removal leaves the whole SVM suite green is untested. Mutants
are found in the source, not hand-listed, so a new guard is covered the day
it lands:

  * `constraints(<expr>)`         -> `constraints(true)`
  * `has_one(<field>) @ <error>,` -> line removed
  * `return Err(<error>.into());` -> `{}` (the `if` body becomes empty)

Overflow (`ok_or(...Overflow)`) and the instruction dispatcher are not
mutated. For each mutant the source is edited in place, built for SBPF v3,
and the full suite in svm-tests/ runs against it; at least one test must
fail. The source is always restored (try/finally).

A survivor fails the run unless it is in ACCEPTED with a reason. Each reason
must say why no test can catch it (another check rejects first, for example).

Usage: python3 bethere-escrow/scripts/mutation_check.py [--list] [<file:line prefix>...]
Exit 1 if an unaccepted mutant survives, or an accepted one is now caught
(so the list cannot go stale).
"""
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
HOME = pathlib.Path.home()
ENV = dict(os.environ)
ENV.pop("RUSTUP_TOOLCHAIN", None)
# Mutants are deliberately broken code; CI's RUSTFLAGS=-D warnings would turn a
# harmless warning (an empty `if` body) into a build failure, i.e. a mutant
# "killed" for the wrong reason. The clean build is linted by test.sh/clippy.
ENV["RUSTFLAGS"] = ""
PROG_TARGET = os.environ.get("ESCROW_MUTANT_TARGET_DIR", str(HOME / ".cargo/target-escrow-mutant"))
OUT = pathlib.Path(PROG_TARGET) / "deploy-mutant"
SVM_ENV = dict(ENV)
SVM_ENV["CARGO_TARGET_DIR"] = os.environ.get("ESCROW_SVM_TARGET_DIR", str(HOME / ".cargo/target-escrow-svm"))
SVM_ENV["ESCROW_SO"] = str(OUT / "bethere_escrow.so")

SOURCES = sorted((ROOT / "src").rglob("*.rs"))
# kani.rs is a proof model (cfg(kani)), not compiled into the program.
SKIP_FILES = {"src/instructions/mod.rs", "src/seeds_golden.rs", "src/kani.rs"}

CONSTRAINT = re.compile(r"constraints\((?P<expr>.*)\)(?P<tail>\s*(?:@.*)?,?\s*)$")
HAS_ONE = re.compile(r"^\s*has_one\(\w+\)\s*@\s*[\w:]+,\s*$")
RETURN_ERR = re.compile(r"^(?P<indent>\s*)return Err\((?P<err>[\w:]+)(?:\.into\(\))?\);\s*$")

# "<file>:<line>" -> why no test can see this mutant. Keep it short and true.
ACCEPTED = {
    # The escrow address is PDA(organizer signer, event_id); a wrong organizer
    # fails that address check first (Quasar InvalidPda, 3002).
    "src/instructions/claim_forfeited.rs:29": "escrow PDA is seeded by the organizer signer",
    "src/instructions/close_event.rs:14": "escrow PDA is seeded by the organizer signer",
    "src/instructions/deactivate_event.rs:22": "escrow PDA is seeded by the organizer signer",
    "src/instructions/cancel_event.rs:27": "escrow PDA is seeded by the organizer signer",
    "src/instructions/reschedule_event.rs:24": "escrow PDA is seeded by the organizer signer",
    # The deposit address is PDA(event_escrow, attendee); a program-owned
    # account at that address always carries that event and attendee.
    "src/instructions/claim_forfeited.rs:36": "deposit PDA is seeded by this escrow",
    "src/instructions/mark_checked_in.rs:22": "deposit PDA is seeded by this escrow",
    "src/instructions/refund.rs:41": "deposit PDA is seeded by the attendee signer",
    "src/instructions/rollover_deposit.rs:41": "source deposit PDA is seeded by the attendee signer",
    "src/instructions/rollover_deposit.rs:42": "source deposit PDA is seeded by the source escrow",
    # Helper no instruction calls; refund.rs inlines its own (refund.rs:115, tested).
    "src/instructions/introspection.rs:21": "dead helper: require_close_deposit_follows_refund is never called",
}


def find_mutants():
    mutants = []
    for path in SOURCES:
        rel = str(path.relative_to(ROOT))
        if rel in SKIP_FILES:
            continue
        lines = path.read_text().split("\n")
        for i, line in enumerate(lines):
            new = None
            m = CONSTRAINT.search(line)
            if m and m.group("expr").strip() != "true":
                new = line[: m.start()] + "constraints(true)" + m.group("tail")
                kind = "constraints"
            elif HAS_ONE.match(line):
                new = ""
                kind = "has_one"
            else:
                m = RETURN_ERR.match(line)
                if m and "Overflow" not in m.group("err"):
                    new = m.group("indent") + "{}"
                    kind = "return Err"
            if new is not None:
                mutants.append((f"{rel}:{i + 1}", kind, line.strip(), path, i, new))
    return mutants


def run(cmd, cwd, env):
    return subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)


def build():
    env = dict(ENV, CARGO_TARGET_DIR=PROG_TARGET)
    return run(["cargo-build-sbf", "--arch", "v3", "--sbf-out-dir", str(OUT)], ROOT, env)


def failing_tests():
    r = run(["cargo", "test", "--locked", "--", "--test-threads=1"], ROOT / "svm-tests", SVM_ENV)
    failed = re.findall(r"^test (\S+) \.\.\. FAILED$", r.stdout, re.M)
    passed = re.findall(r"^test (\S+) \.\.\. ok$", r.stdout, re.M)
    if not failed and not passed:
        sys.exit("svm-tests produced no results:\n" + r.stdout[-2000:] + r.stderr[-2000:])
    return failed


def main():
    mutants = find_mutants()
    if "--list" in sys.argv:
        for key, kind, orig, *_ in mutants:
            print(f"{key:45} {kind:12} {orig}")
        print(f"{len(mutants)} mutants")
        return
    stale = set(ACCEPTED) - {m[0] for m in mutants}
    if stale:
        sys.exit(f"ACCEPTED names guards that no longer exist: {sorted(stale)}")
    only = [a for a in sys.argv[1:] if not a.startswith("--")]
    if only:
        mutants = [m for m in mutants if any(m[0].startswith(o) for o in only)]
    survivors, caught_accepted, unbuildable = [], [], []
    for key, kind, orig, path, idx, new in mutants:
        src = path.read_text()
        lines = src.split("\n")
        lines[idx] = new
        try:
            path.write_text("\n".join(lines))
            b = build()
            failed = failing_tests() if b.returncode == 0 else None
        finally:
            path.write_text(src)
        if failed is None:
            # Typically a bounds check: without it an index can panic, and an
            # SBF program with a reachable panic does not link (`abort`). Such
            # a mutant cannot be deployed, so it needs no test; say so loudly
            # in case the cause is something else.
            last = [ln for ln in b.stderr.splitlines() if "error" in ln][:1]
            print(f"{key:45} {kind:12} does not build: {last[0].strip() if last else '?'}", flush=True)
            unbuildable.append(key)
            continue
        if failed:
            verdict = f"caught by {len(failed)}: {failed[0].split('::')[-1]}"
            if key in ACCEPTED:
                caught_accepted.append(key)
                verdict += "  (listed as ACCEPTED: remove it)"
        elif key in ACCEPTED:
            verdict = f"survives, accepted: {ACCEPTED[key]}"
        else:
            verdict = "SURVIVES (no test fails without this guard)"
            survivors.append(key)
        print(f"{key:45} {kind:12} {verdict}", flush=True)
    print(f"\n{len(mutants)} mutants, {len(survivors)} unaccepted survivors, "
          f"{len(caught_accepted)} stale ACCEPTED entries, {len(unbuildable)} do not build")
    if survivors or caught_accepted:
        sys.exit(1)


if __name__ == "__main__":
    main()
