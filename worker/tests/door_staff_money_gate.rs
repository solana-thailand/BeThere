//! Door staff check people in; they do not handle money.
//!
//! Being assigned to an event as staff passes `resolve_event_with_access`.
//! Every deposit handler (slip verify and list, comp, refunds, holds, credit,
//! escrow queues) must go through `resolve_event_for_money` instead, which
//! also refuses the `Staff` role. The platform-wide credit total spans every
//! organization, so it is super admin only.
//!
//! Source guards: these handlers need D1, KV and a JWT, which the native test
//! target has none of.

use std::{
    fs,
    path::{Path, PathBuf},
};

fn strip_comments(body: &str) -> String {
    body.lines()
        .map(|line| match line.find("//") {
            Some(idx) => &line[..idx],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn source(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let body = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} is unreadable: {e} — was the module moved?"));
    strip_comments(&body)
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()));
    for entry in entries.flatten() {
        let path = entry.path();
        match path.is_dir() {
            true => rust_files(&path, out),
            false if path.extension().is_some_and(|ext| ext == "rs") => out.push(path),
            false => {}
        }
    }
}

fn deposit_handlers() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/handlers/deposit");
    let mut files = Vec::new();
    rust_files(&dir, &mut files);
    assert!(
        files.len() > 10,
        "src/handlers/deposit looks empty — was it moved?"
    );
    files
        .into_iter()
        .map(|path| {
            let body = fs::read_to_string(&path).expect("readable");
            (path, strip_comments(&body))
        })
        .collect()
}

#[test]
fn no_deposit_handler_uses_the_door_staff_gate() {
    let offenders: Vec<String> = deposit_handlers()
        .into_iter()
        .filter(|(_, code)| code.contains("resolve_event_with_access"))
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(
        offenders.is_empty(),
        "these deposit handlers let door staff through; use resolve_event_for_money: {offenders:?}"
    );
}

#[test]
fn the_money_handlers_use_the_money_gate() {
    let uses: usize = deposit_handlers()
        .iter()
        .map(|(_, code)| code.matches("resolve_event_for_money(").count())
        .sum();
    assert!(
        uses >= 16,
        "expected at least 16 money-gated deposit handlers, found {uses}; \
         a handler lost its gate or the count moved"
    );
}

#[test]
fn the_money_gate_refuses_door_staff() {
    let ext = source("src/handlers/ext.rs");
    let money = ext
        .find("pub async fn resolve_event_for_money(")
        .expect("ext.rs no longer defines resolve_event_for_money");
    let money_body = &ext[money..];
    let money_body = &money_body[..money_body.find("\n}\n").expect("function end")];
    assert!(
        money_body.contains("resolve_event_for_organizer("),
        "the money gate must go through the organizer gate"
    );
    // The organizer gate is what refuses door staff (also used by the venue list).
    let start = ext
        .find("pub async fn resolve_event_for_organizer(")
        .expect("ext.rs no longer defines resolve_event_for_organizer");
    let body = &ext[start..];
    let end = body.find("\n}\n").expect("function end");
    let body = &body[..end];
    assert!(
        body.contains("resolve_event_with_access("),
        "the money gate must still require event access first"
    );
    let staff = body
        .find("UserRole::Staff =>")
        .expect("the money gate must match the Staff role explicitly");
    assert!(
        body[staff..]
            .trim_start_matches("UserRole::Staff =>")
            .contains("Err(AppError::Forbidden"),
        "the Staff arm must refuse with 403"
    );
}

#[test]
fn the_platform_credit_total_is_super_admin_only() {
    let code = source("src/handlers/deposit/thb/handlers/hold_admin.rs");
    let start = code
        .find("pub async fn credit_liability_handler(")
        .expect("credit_liability_handler moved");
    let body = &code[start..];
    let gate = body
        .find("require_super_admin(")
        .expect("credit_liability_handler must call require_super_admin");
    let read = body
        .find("credit_ledger::liability(")
        .expect("credit_liability_handler no longer reads the ledger");
    assert!(
        gate < read,
        "the super admin check must run before the ledger read"
    );
}
