//! Notification enrollment must consume the signed verification attestation,
//! not a wallet→email lookup or the legacy credit identity heuristic.
#[test]
fn only_verified_google_callback_can_mint_email_attestation() {
    let callback = include_str!("../src/handlers/auth.rs");
    assert_eq!(callback.matches("create_verified_email_jwt(").count(), 1);
    let issuer = callback.find("create_verified_email_jwt(").unwrap();
    assert!(callback[..issuer].contains("auth::handle_callback(&code, &state).await"));
    let validator = include_str!("../src/auth.rs");
    // The failure is tagged with a reason for the login page (CallbackFailure),
    // but must still stop the callback before any session is minted.
    assert!(validator.contains(
        "validate_google_identity(&user_info).map_err(|e| (CallbackFailure::UnverifiedEmail, e))?"
    ));
    let wallet_flow = callback.split("pub async fn wallet_verify").last().unwrap();
    assert!(!wallet_flow.contains("create_verified_email_jwt("));
}

#[test]
fn registration_uses_attestation_instead_of_wallet_link() {
    let signup = include_str!("../src/handlers/register/signup.rs");
    let write = signup
        .split("crate::db::attendees::upsert_attendee(")
        .nth(1)
        .unwrap()
        .split(").await")
        .next()
        .unwrap();
    // rustfmt puts .await on its own line; bound the inspected call at that token.
    let write = write.split(".await").next().unwrap();
    assert!(write.contains("notify_proven_email"));
    assert!(!write.contains("credit_identity_ok"));
    // Owner 2026-12-16 (plan 054 option b): besides the attestation, only a
    // sign-in wallet whose *verified* link is this email enrols. Not the
    // credit heuristic, not a contact or badge wallet.
    let rule = signup
        .split("let wallet_link_proves_email")
        .nth(1)
        .unwrap()
        .split("let notify_proven_email = claims.email_verified || wallet_link_proves_email;")
        .next()
        .unwrap();
    assert!(rule.contains("find_verified_email_by_wallet(db, claims.sub.trim())"));
    assert!(rule.contains("bound.eq_ignore_ascii_case(&email)"));
}
