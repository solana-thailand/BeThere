# Mainnet Deployment Checklist

The ordered steps to put the `bethere-escrow` program on Solana mainnet-beta
and point the production Worker at it. Every step here is the **owner's** call:
it spends real SOL, moves an upgrade authority, or deploys prod.

Rewritten 2026-12-01. The earlier version deployed the wrong file
(`event_checkin.so`), used an environment that does not exist
(`--env production`, `deploy.sh production`), set secrets the Worker never
reads (`USDC_MINT`, `SOLANA_ESCROW_PROGRAM_ID`), and had no audit or multisig
step. `.handovers/135` repeated those commands; it now carries a correction.

---

## 0. Gate: do not start until all of these are true

- [ ] `docs/mainnet_readiness_runbook.md`: every item in its sign-off gate is
      ticked. Its Status table says what is still open.
- [ ] External audit (runbook 4.1/4.1a) is complete. Decide **before**
      submitting whether audit findings F5/F7/F8 (`docs/escrow-audit-2026-08-13.md`)
      go in. The binary you deploy must be the binary that was audited.
- [ ] The Squads multisig that will hold the upgrade authority exists, and
      its members and key custody are written down (runbook 4.2).
- [ ] `scripts/check_sbpf_v3_gate.sh` has been run if the toolchain changed
      since the audit (`.issues/123`).
- [ ] The Helius API key has been rotated since 2026-11-23 (the old one is in
      public git history).

---

## 1. Where each mainnet value lives

| Value | Where | How it changes |
|---|---|---|
| Cluster | `SOLANA_CLUSTER` in the top-level `[vars]` of `worker/wrangler.toml` (prod). Staging has its own in `[env.staging.vars]`. | Code change + PR. `"mainnet-beta"` fails loudly while the program id below is empty. |
| USDC mint | `USDC_MINT_MAINNET` in `worker/src/solana_escrow/mod.rs` = `EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v` | Already set. Pinned by `worker/tests/usdc_mint_guard.rs`. **Not** a secret. |
| Escrow program id | `ESCROW_PROGRAM_ID_MAINNET` in `worker/src/solana_escrow/mod.rs` (empty today). The indexer reads the same value via `escrow_program_id()`. | Code change + PR after step 3. |
| RPC | `HELIUS_RPC_URL` in the top-level `[vars]` (already `https://mainnet.helius-rpc.com`), plus the `HELIUS_API_KEY` secret | Rotate: `npx wrangler secret put HELIUS_API_KEY` from `worker/` (no `--env` = prod). |
| Production environment | The **top-level** config. There is no `[env.production]`. | `worker/deploy.sh` with no argument deploys prod. |

---

## 2. Build the audited binary

```bash
cd bethere-escrow
quasar build
shasum -a 256 target/deploy/bethere_escrow.so
```

- Compare the hash with the one in the audit report. If they differ, stop.
- Read the file by its exact path. The shared cargo target can hold other
  projects' `.so` files, so never pick a file by modification time.
- Rent depends on the final size: `solana rent <bytes> -u mainnet-beta`.
  Fund the deployer with that plus about 0.1 SOL for fees.

---

## 3. Deploy the program and hand the authority to the multisig

```bash
# A fresh mainnet program keypair. Store it with the custody plan from §0.
solana-keygen new -o <mainnet-program-keypair.json>

solana program deploy bethere-escrow/target/deploy/bethere_escrow.so \
  --program-id <mainnet-program-keypair.json> \
  --keypair <deployer.json> \
  -u mainnet-beta

# Prove the deployed bytes are the audited bytes (read-only).
PROGRAM_ID=<MAINNET_PROGRAM_ID> CLUSTER_URL=mainnet-beta \
  bash scripts/verify_devnet_binary.sh

# Move the upgrade authority to the Squads vault. The vault cannot sign,
# hence the skip flag.
solana program set-upgrade-authority <MAINNET_PROGRAM_ID> \
  --new-upgrade-authority <SQUADS_VAULT_ADDRESS> \
  --skip-new-upgrade-authority-signer-check \
  --keypair <deployer.json> \
  -u mainnet-beta

solana program show <MAINNET_PROGRAM_ID> -u mainnet-beta   # Authority = the vault
```

Then publish the verified-build badge (runbook 4.4).

---

## 4. Ship the program id, then cut over separately

Two separate deploys, so the code change and the cluster flip can each be
rolled back on their own (`docs/mainnet_canary_mitigation_runbook.md`, Path A).

**4a. The program id, still on devnet.**
1. PR: set `ESCROW_PROGRAM_ID_MAINNET` to the new id. Keep `SOLANA_CLUSTER = "devnet"`.
2. CI green, merge, deploy staging, then prod (back up D1 first, as for every
   prod deploy). Nothing changes for users yet.

**4b. The cutover.**
1. Register the mainnet Helius webhook for the program (runbook 4.5).
2. Back up prod D1:
   `npx wrangler d1 export bethere-db --remote --output backup-$(date +%Y%m%d).sql`
   (keep it out of git).
3. PR: set the top-level `SOLANA_CLUSTER = "mainnet-beta"`. Staging stays on devnet.
4. Note the current prod version (`npx wrangler deployments list`) as the
   rollback target, then deploy prod: `bash worker/deploy.sh`.

---

## 5. Verify

```bash
curl -s https://bethere.solana-thailand.workers.dev/api/health
```

Expect `cluster` and `solana.escrow_cluster` = `mainnet-beta`,
`solana.rpc_cluster` = `mainnet-beta`, `solana.consistent` = `true` and an empty
`solana.warnings`.

Then:
- run `scripts/verify/post_deploy_smoke.sh` against prod (see its header; it
  writes, so it needs `--i-know-this-writes` and the smoke token);
- run one small canary event with real USDC end to end: deposit, check-in,
  refund, close (`docs/mainnet_canary_mitigation_runbook.md`).

---

## 6. Rollback

- Worker: `npx wrangler rollback <version-id>` to the version noted in 4b.
- Flipping back to devnet does **not** move funds. Deposits already made on
  mainnet stay in mainnet vaults and must be refunded on mainnet, which needs a
  Worker that can still build mainnet transactions.
- The program: an upgrade now needs the multisig. That is the point.

---

## 7. After launch

- Sweep the deployer's leftover SOL back to the treasury:
  `solana transfer <TREASURY> ALL --keypair <deployer.json> -u mainnet-beta`.
- Closing the program later also needs the multisig, and only after every
  vault is empty.
