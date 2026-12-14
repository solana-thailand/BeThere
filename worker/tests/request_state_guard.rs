//! The API router is built once per isolate (`lib.rs` `api_router`), so the
//! `AppState` it stores has no request context (`worker_ctx: None`). Handlers
//! and middleware get this request's context through `RequestState`.
//!
//! A handler written with `State<AppState>` compiles, passes clippy and reads
//! like the old code, but its `worker_ctx` is always `None`. Every
//! `wait_until` it would have started (Sheets sync, edge cache store, Slack
//! alert) is then skipped or run inline, with no error. This guard keeps that
//! extractor out of `worker/src`, and pins the two halves of the wiring.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Code lines only: a doc or line comment may name the old extractor.
fn code_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
}

#[test]
fn no_handler_extracts_the_context_free_router_state() {
    let mut files = Vec::new();
    rust_files(&src(), &mut files);
    assert!(files.len() > 100, "walked only {} files", files.len());

    let mut offenders = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("read source");
        for (n, line) in code_lines(&text) {
            let compact: String = line.split_whitespace().collect();
            if compact.contains("State<AppState>")
                || compact.contains("State<crate::state::AppState>")
            {
                offenders.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "use `crate::state::RequestState(state): crate::state::RequestState` instead; \
         `State<AppState>` has no worker_ctx on the per-isolate router:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn every_request_carries_its_context_into_the_cached_router() {
    let lib = fs::read_to_string(src().join("lib.rs")).expect("read lib.rs");
    assert!(
        lib.contains("static API_ROUTER"),
        "the API router is no longer cached per isolate"
    );
    assert!(
        lib.contains("insert(state::RequestCtx("),
        "fetch no longer puts this request's Context in the extensions"
    );
    let state = fs::read_to_string(src().join("state.rs")).expect("read state.rs");
    assert!(
        state.contains("parts.extensions.get::<RequestCtx>()"),
        "RequestState no longer reads the request's Context"
    );
}
