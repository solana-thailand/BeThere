//! Serde `default = "..."` helpers shared across the event submodules.

/// Helper for serde default = true.
pub(super) fn default_true() -> bool {
    true
}

/// A bool that defaults to `true` when the key is absent **or** `null`.
///
/// `#[serde(default = "default_true")]` alone covers only an absent key; an
/// explicit `null` would fail the whole document. Pair the two:
/// `#[serde(default = "default_true", deserialize_with = "null_as_true")]`.
pub fn null_as_true<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<bool> = serde::Deserialize::deserialize(deserializer)?;
    Ok(value.unwrap_or(true))
}
