//! Staging vs production from the host, and the scanner's cross-system check
//! (12 Dec 2026: production tickets scanned on the staging scanner).

use event_checkin_domain::deploy_env::{DeployEnv, qr_host, scan_mismatch};

const PROD: &str = "bethere.solana-thailand.workers.dev";
const STAGING: &str = "bethere-staging.solana-thailand.workers.dev";

#[test]
fn the_real_hosts_are_told_apart() {
    assert_eq!(DeployEnv::from_host(PROD), DeployEnv::Production);
    assert_eq!(DeployEnv::from_host(STAGING), DeployEnv::Staging);
    assert_eq!(
        DeployEnv::from_host("BETHERE-STAGING.solana-thailand.workers.dev"),
        DeployEnv::Staging
    );
}

#[test]
fn production_never_shows_the_banner() {
    assert!(!DeployEnv::Production.shows_banner());
    assert!(DeployEnv::Staging.shows_banner());
    assert!(!DeployEnv::Local.shows_banner());
    // Unknown hosts (a future custom domain) are production, not staging.
    assert_eq!(
        DeployEnv::from_host("bethere.example.org"),
        DeployEnv::Production
    );
    assert_eq!(DeployEnv::from_host(""), DeployEnv::Production);
    // "staging" further right in the name is not the staging worker.
    assert_eq!(
        DeployEnv::from_host("bethere.staging-notes.dev"),
        DeployEnv::Production
    );
}

#[test]
fn local_hosts_with_and_without_ports() {
    for host in [
        "localhost",
        "localhost:8787",
        "127.0.0.1:8080",
        "[::1]:8787",
        "app.localhost",
    ] {
        assert_eq!(DeployEnv::from_host(host), DeployEnv::Local, "{host}");
    }
    assert_eq!(
        DeployEnv::from_host(&format!("{STAGING}:443")),
        DeployEnv::Staging
    );
}

#[test]
fn qr_host_reads_the_ticket_url() {
    assert_eq!(
        qr_host(&format!("https://{PROD}/staff/?scan=01a2")),
        Some(PROD)
    );
    assert_eq!(qr_host(&format!("HTTPS://{STAGING}?scan=x")), Some(STAGING));
    assert_eq!(
        qr_host("http://localhost:8787/staff/?scan=x"),
        Some("localhost:8787")
    );
    assert_eq!(qr_host("01a26474-aaaa-bbbb"), None);
    assert_eq!(qr_host("gst-abc123"), None);
    assert_eq!(qr_host("https://"), None);
}

#[test]
fn a_production_ticket_on_the_staging_scanner_is_named() {
    let ticket = format!("https://{PROD}/staff/?scan=01a26474");
    assert_eq!(scan_mismatch(&ticket, STAGING), Some(DeployEnv::Production));
    let ticket = format!("https://{STAGING}/staff/?scan=01a26474");
    assert_eq!(scan_mismatch(&ticket, PROD), Some(DeployEnv::Staging));
}

#[test]
fn same_system_raw_ids_and_local_pass() {
    assert_eq!(
        scan_mismatch(&format!("https://{PROD}/staff/?scan=x"), PROD),
        None
    );
    assert_eq!(
        scan_mismatch(&format!("https://{STAGING}/staff/?scan=x"), STAGING),
        None
    );
    assert_eq!(scan_mismatch("01a26474-raw-id", STAGING), None);
    // A QR pointing at a foreign site is not "the production scanner": the
    // page would otherwise offer a button to it.
    assert_eq!(
        scan_mismatch("https://evil.example.com/staff/?scan=x", STAGING),
        None
    );
    assert_eq!(
        scan_mismatch("https://bethere.evil.workers.dev/staff/?scan=x", STAGING),
        None
    );
    // A local worker started with the production SERVER_URL must still scan.
    assert_eq!(
        scan_mismatch(&format!("https://{PROD}/staff/?scan=x"), "localhost:8787"),
        None
    );
}
