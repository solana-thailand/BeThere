//! The public event response carries the escrow's cluster, so the deposit
//! card can say "Devnet USDC" before anyone registers (.issues/199).

#[test]
fn public_event_response_names_the_escrow_cluster() {
    let src = include_str!("../src/handlers/public_event.rs");
    assert!(
        src.contains(
            "\"escrow_cluster\".to_string(),\n        json!(crate::solana_escrow::cluster()),"
        ),
        "public_event.rs must insert escrow_cluster from solana_escrow::cluster()"
    );
}
