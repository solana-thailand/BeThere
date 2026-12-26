//! The key BeThere signs Live commands with: one per deployment, held as the
//! Worker secret `BADGE_COMMAND_KEY` (the 32-byte Ed25519 seed, base64).
//! Badges hold the public half (`admin_key`). Unset: commands answer 503-ish
//! "not set up" and tickets carry no `admin_key`.

use std::sync::OnceLock;

use ed25519_dalek::{Signer, SigningKey};

use super::wire;

/// A command signer. `Debug` shows the public key only.
pub struct CommandSigner {
    key: SigningKey,
    public_b64: String,
}

impl std::fmt::Debug for CommandSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommandSigner")
            .field("public", &self.public_b64)
            .finish_non_exhaustive()
    }
}

impl CommandSigner {
    /// From the base64 32-byte seed; `None` for anything else.
    pub fn from_seed_b64(seed_b64: &str) -> Option<Self> {
        let seed = wire::key_from_b64(seed_b64)?;
        let key = SigningKey::from_bytes(&seed);
        let public_b64 = wire::to_b64(key.verifying_key().as_bytes());
        Some(Self { key, public_b64 })
    }

    /// The public key badges verify with, base64.
    pub fn public_b64(&self) -> &str {
        &self.public_b64
    }

    /// Sign `text`; the signature as base64.
    pub fn sign_b64(&self, text: &str) -> String {
        wire::to_b64(&self.key.sign(text.as_bytes()).to_bytes())
    }

    /// The mesh message for `cmd`, signed for `tag`.
    pub fn mesh_message(
        &self,
        tag: &str,
        seq: i64,
        expires: i64,
        cmd: &wire::Command,
    ) -> wire::MeshMessage {
        wire::MeshMessage {
            s: seq,
            x: expires,
            c: cmd.name().to_string(),
            a: cmd.arg(),
            g: self.sign_b64(&wire::command_text(tag, seq, expires, cmd)),
        }
    }
}

static SIGNER: OnceLock<Option<CommandSigner>> = OnceLock::new();

/// Read `BADGE_COMMAND_KEY` once per isolate.
pub(crate) fn seed_from_env(env: &worker::Env) {
    if SIGNER.get().is_some() {
        return;
    }
    let signer = env
        .secret("BADGE_COMMAND_KEY")
        .ok()
        .and_then(|s| CommandSigner::from_seed_b64(&s.to_string()));
    let _ = SIGNER.set(signer);
}

/// The signer, when this deployment has one.
pub fn signer() -> Option<&'static CommandSigner> {
    SIGNER.get().and_then(Option::as_ref)
}
