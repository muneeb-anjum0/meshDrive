use crate::Args;
use meshdrive_client::{Error, ErrorCode, Stage};
use serde_json::{Value, json};
use std::{
    io::{IsTerminal, Write},
    sync::Mutex,
    time::Instant,
};

pub fn failure(e: &Error) -> (u8, &'static str) {
    use Error::*;
    match e {
        Invalid => (2, "invalid_input"),
        Missing => (3, "missing_credential"),
        Unauthorized => (3, "unauthorized"),
        Forbidden => (3, "forbidden"),
        Connection => (4, "connection"),
        Tls => (4, "tls"),
        Timeout => (4, "timeout"),
        Integrity | Server(ErrorCode::IntegrityError | ErrorCode::ChunkIntegrityFailure) => {
            (5, "integrity")
        }
        Local => (6, "local_io"),
        Exists => (6, "already_exists"),
        Sync => (6, "directory_sync"),
        Unknown => (7, "outcome_unknown"),
        Cancelled => (130, "cancelled"),
        Protocol => (1, "protocol"),
        Malformed => (1, "invalid_response"),
        NotFound => (1, "not_found"),
        Server(ErrorCode::InsufficientCapacity | ErrorCode::InsufficientReplicas) => {
            (1, "insufficient_capacity")
        }
        Server(ErrorCode::Conflict | ErrorCode::IdempotencyConflict) => (1, "conflict"),
        Server(_) => (1, "coordinator"),
    }
}
pub fn diagnostic(err: &Error, machine: bool) -> u8 {
    let (code, kind) = failure(err);
    let server = match err {
        Error::Server(c) => Some(*c),
        _ => None,
    };
    let message = if machine {
        json!({"error":kind,"message":err.to_string(),"exit":code,"server_code":server}).to_string()
    } else {
        format!("meshdrive: {err}")
    };
    let _ = writeln!(std::io::stderr(), "{message}");
    code
}
fn safe(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            if c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
            .chars()
            .collect::<Vec<_>>()
        })
        .collect()
}
fn render(w: &mut impl Write, v: &Value, indent: usize) -> std::io::Result<()> {
    let pad = " ".repeat(indent);
    match v {
        Value::Array(a) if a.is_empty() => writeln!(w, "{pad}(empty)"),
        Value::Array(a) => {
            for (i, item) in a.iter().enumerate() {
                writeln!(w, "{pad}[{}]", i + 1)?;
                render(w, item, indent + 2)?
            }
            Ok(())
        }
        Value::Object(map) => {
            for (k, v) in map {
                let label = safe(&k.replace('_', " "));
                if v.is_object() || v.is_array() {
                    writeln!(w, "{pad}{label}")?;
                    render(w, v, indent + 2)?
                } else if !v.is_null() {
                    write!(w, "{pad}{label:<24} ")?;
                    render(w, v, 0)?
                }
            }
            Ok(())
        }
        Value::String(s) => writeln!(w, "{pad}{}", safe(s)),
        _ => writeln!(w, "{pad}{v}"),
    }
}
pub fn display(args: &Args, value: &Value) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    if args.json {
        writeln!(out, "{value}")?
    } else if !args.quiet {
        render(&mut out, value, 0)?
    }
    out.flush()
}
pub fn progress(args: &Args) -> impl Fn(Stage, u64, u64) + Send + Sync + 'static {
    let enabled = !args.json
        && !args.quiet
        && std::io::stderr().is_terminal()
        && std::io::stdout().is_terminal();
    let start = Instant::now();
    let prev = Mutex::new(None);
    move |stage, n, total| {
        if enabled && let Ok(mut last) = prev.lock() {
            let elapsed = start.elapsed().as_secs();
            if *last != Some((stage, elapsed)) {
                let _ = writeln!(
                    std::io::stderr(),
                    "{stage:?}  {n}/{total} bytes  {elapsed}s"
                );
                *last = Some((stage, elapsed));
            }
        }
    }
}
