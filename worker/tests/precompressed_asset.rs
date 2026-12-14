//! The Worker serves the frontend wasm pre-compressed (`.issues/135` §6.3).
//! These pin the two pure decisions that route and negotiate it: routing the
//! wrong path through the Worker, or sending brotli to a client that refused
//! it, both end in a blank app rather than a slow one.

use event_checkin_worker::precompressed::{
    PRECOMPRESSED_ASSETS, accepts_brotli, is_precompressed_asset, precompressed_asset,
};

#[test]
fn only_the_trunk_wasm_is_routed() {
    assert!(is_precompressed_asset(
        "/event-checkin-frontend-9ca2d4c145396600_bg.wasm"
    ));
    for path in [
        "/event-checkin-frontend-9ca2d4c145396600.js",
        "/event-checkin-frontend-_bg.wasm",
        "/event-checkin-frontend-9ca2d4c145396600_bg.wasm.br",
        "/snippets/event-checkin-frontend-x/event-checkin-frontend-1_bg.wasm",
        "/api/event-checkin-frontend-1_bg.wasm",
        "/",
    ] {
        assert!(!is_precompressed_asset(path), "{path} must not be routed");
    }
}

#[test]
fn brotli_is_sent_only_when_accepted() {
    for accepted in [
        "gzip, deflate, br, zstd",
        "br",
        "BR",
        "gzip;q=1.0, br;q=0.5",
        " br ; q=1",
    ] {
        assert!(accepts_brotli(accepted), "{accepted:?} accepts br");
    }
    for refused in [
        "",
        "gzip, deflate",
        "br;q=0",
        "br; q=0.0",
        "brotli",
        "gzip;q=0.5, *;q=0.1",
    ] {
        assert!(!accepts_brotli(refused), "{refused:?} does not accept br");
    }
}

#[test]
fn the_vendored_jsqr_is_routed_as_javascript() {
    let asset = precompressed_asset("/jsqr-1.4.0.js").expect("jsQR is routed");
    assert_eq!(asset.content_type, "text/javascript");
    assert_eq!(
        precompressed_asset("/event-checkin-frontend-1_bg.wasm").map(|a| a.content_type),
        Some("application/wasm")
    );
    for path in [
        "/jsqr-1.4.0.LICENSE.txt",
        "/jsqr-1.4.0.js.br",
        "/jsqr-.js",
        "/snippets/x/jsqr-1.4.0.js",
        "/api/jsqr-1.4.0.js",
    ] {
        assert!(!is_precompressed_asset(path), "{path} must not be routed");
    }
}

/// The table, `wrangler.toml`'s `run_worker_first` and `build.sh`'s
/// precompress list must name the same files. A table entry without its glob
/// is never routed to the Worker (a silent loss of the saving); a glob
/// without an entry sends that path to the SPA fallback instead of the file.
/// `/media/*` is routed to the Worker for byte ranges, not compression
/// (`src/media.rs`); `tests/media_path.rs` pins it.
const MEDIA_GLOB: &str = "/media/*";
/// The static home (.plans/045 R4.9, `src/home.rs`): routed to the Worker,
/// not a precompressed file.
const HOME_PATH: &str = "/";

#[test]
fn table_routes_and_build_list_agree() {
    const WRANGLER: &str = include_str!("../wrangler.toml");
    const BUILD: &str = include_str!("../../frontend-leptos/build.sh");
    let line = WRANGLER
        .lines()
        .find(|l| l.trim_start().starts_with("run_worker_first"))
        .expect("run_worker_first moved");
    let globs: Vec<&str> = line
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|g| *g != "/api/*" && *g != MEDIA_GLOB && *g != HOME_PATH)
        .collect();
    let expected: Vec<String> = PRECOMPRESSED_ASSETS
        .iter()
        .map(|a| format!("{}*{}", a.prefix, a.suffix))
        .collect();
    assert_eq!(globs, expected);
    for a in &PRECOMPRESSED_ASSETS {
        let dist = format!("dist{}*{}", a.prefix, a.suffix);
        assert!(
            BUILD.contains(&dist),
            "build.sh does not precompress {dist}"
        );
    }
}

/// The frontend size gate judges these assets at the size of their `.br`
/// sibling (what the Worker serves). Its patterns must name every asset in
/// `PRECOMPRESSED_ASSETS`, or the gate would judge a served-br11 file at q4.
#[test]
fn size_gate_knows_every_precompressed_asset() {
    let gate = include_str!("../../scripts/verify/frontend_size_budget.sh");
    for asset in event_checkin_worker::precompressed::PRECOMPRESSED_ASSETS {
        let prefix = asset.prefix.trim_start_matches('/');
        let suffix = asset.suffix.replace('.', "\\.");
        let pattern = format!("/^{prefix}.+{suffix}$/");
        assert!(gate.contains(&pattern), "gate lacks {pattern}");
    }
}

/// The JS entry point serves the brotli hot path itself, off the Rust side
/// (streaming the body through wasm cost 46-186 ms CPU per download on the
/// free plan's 10 ms; the 12 Dec door hang). Its table must name exactly the
/// assets of `PRECOMPRESSED_ASSETS`, with the same content types, and the
/// build must ship that file as the entry point.
#[test]
fn the_js_shim_serves_the_same_assets() {
    const SHIM: &str = include_str!("../js/shim.mjs");
    const WRANGLER: &str = include_str!("../wrangler.toml");
    let start = SHIM
        .find("const PRECOMPRESSED = [")
        .expect("JS table moved");
    let table = &SHIM[start..start + SHIM[start..].find("];").expect("table end")];
    let rows = table.matches("[\"").count();
    assert_eq!(
        rows,
        PRECOMPRESSED_ASSETS.len(),
        "JS and Rust tables differ in length"
    );
    for a in &PRECOMPRESSED_ASSETS {
        let row = format!(
            "[\"{}\", \"{}\", \"{}\"]",
            a.prefix, a.suffix, a.content_type
        );
        assert!(table.contains(&row), "JS table lacks {row}");
    }
    for needle in [
        "encodeBody: \"manual\"",
        "\"content-encoding\", \"br\"",
        "return imports.fetch(request, env, ctx);",
        "export { EventDurableObject }",
    ] {
        assert!(SHIM.contains(needle), "shim lost `{needle}`");
    }
    assert!(WRANGLER.contains("main = \"build/worker/shim.mjs\""));
    assert!(WRANGLER.contains("cp js/shim.mjs build/worker/shim.mjs"));
}
