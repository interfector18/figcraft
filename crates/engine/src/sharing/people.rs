//! Who is let into a file by name, on a server behind a sign-in proxy that lets people in by name
//! (`people_access`, see the server's docs): `collab.whoami` says who the proxy says you are,
//! `collab.access` lists who is let into a file, `collab.setAccess` lets someone in (or no longer)
//! when you may share the file, and `collab.directory` lists the people the server has seen signed
//! in, to pick from. Each defaults to the server and file of the open file's session.
//!
//! In the browser build the sign-in rides on the page's cookie, so these work there as they are;
//! the desktop app reaches such a server only through a tunnel that names nobody.

use figcraft_collab::message::{Access, Admin, AdminReply};
use serde_json::{Value, json};

use crate::cmd::CommandSpec;
use crate::live::{NetReply, NetRequest};
use crate::online::plain_server;
use crate::params::{req_string, string};
use crate::{EngineError, Result, Session, bad, spec};

/// Longest user or group name taken from an answer, in characters.
const MAX_NAME: usize = 128;

/// `s` made safe to show: one line, at most `n` characters.
fn clean(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(n).collect()
}

/// The server and file id of the open file's session, read from its WebSocket address
/// (`wss://host/path/?file=…&token=…`): `None` without a session on a server.
pub fn session_file(s: &Session) -> Option<(String, String)> {
    let url = &s.live().info.as_ref()?.url;
    let (server, query) = url.split_once('?')?;
    let file = query.split('&').find_map(|kv| kv.strip_prefix("file="))?;
    let ok = !file.is_empty() && file.len() <= 64 && file.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (ok && (server.starts_with("ws://") || server.starts_with("wss://"))).then(|| (server.to_string(), file.to_string()))
}

/// The server `p` names, else the open file's.
fn server_of(s: &Session, cmd: &str, p: &Value) -> Result<String> {
    match string(p, "server").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        Some(server) => Ok(plain_server(&server)),
        None => session_file(s).map(|(server, _)| server).ok_or_else(|| bad(cmd, "say which server (`server`), or open a file that is on one")),
    }
}

/// The server and file `p` names, else the open file's.
fn file_of(s: &Session, cmd: &str, p: &Value) -> Result<(String, String)> {
    match string(p, "file").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        Some(file) => Ok((server_of(s, cmd, p)?, file)),
        None => session_file(s).ok_or_else(|| bad(cmd, "say which file (`file` and `server`), or open a file that is on a server")),
    }
}

/// Ask `server` on a hosting connection that names no file.
fn ask(s: &mut Session, cmd: &str, server: &str, req: Admin) -> Result<AdminReply> {
    let req = NetRequest::Hosting { server: server.to_string(), file: String::new(), owner: String::new(), req: Some(req) };
    match s.net(req)?.0 {
        NetReply::Hosting(Ok((_, Some(AdminReply::Failed { reason })))) | NetReply::Hosting(Err(reason)) => Err(EngineError::Other(reason)),
        NetReply::Hosting(Ok((_, Some(reply)))) => Ok(reply),
        _ => Err(EngineError::Other(format!("{cmd}: the server answered something else"))),
    }
}

/// `user:<name>` or `group:<name>`, tidied, from what a command was given (a bare name is a user).
fn who_param(cmd: &str, p: &Value) -> Result<String> {
    let who = req_string(cmd, p, "who")?;
    let who = who.trim();
    let (kind, name) = who.split_once(':').unwrap_or(("user", who));
    let name = name.trim();
    if !matches!(kind, "user" | "group") || name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(|c| c.is_control() || c == ',') {
        return Err(bad(cmd, "`who` must be a user name, user:<name> or group:<name>"));
    }
    Ok(format!("{kind}:{name}"))
}

fn whoami(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "collab.whoami";
    let server = server_of(s, CMD, p)?;
    match ask(s, CMD, &server, Admin::Whoami)? {
        AdminReply::You { user, name, groups, admin } => Ok(json!({
            "server": server,
            "user": clean(&user, MAX_NAME),
            "name": clean(&name, MAX_NAME),
            "groups": groups.iter().take(64).map(|g| clean(g, MAX_NAME)).collect::<Vec<_>>(),
            "admin": admin,
        })),
        _ => Err(bad(CMD, "the server answered something else")),
    }
}

/// Who is let into `file` on `server`, as `collab.access` gives it.
fn access_json(s: &mut Session, cmd: &str, server: &str, file: &str) -> Result<Value> {
    match ask(s, cmd, server, Admin::Access { file: file.to_string() })? {
        AdminReply::Access { share, grants } => {
            let grants: Vec<Value> = grants
                .iter()
                .take(500)
                .filter_map(|g| {
                    let (kind, name) = g.who.split_once(':')?;
                    matches!(kind, "user" | "group").then(|| {
                        json!({
                            "who": clean(&g.who, MAX_NAME + 6),
                            "kind": kind,
                            "id": clean(name, MAX_NAME),
                            "name": clean(&g.name, MAX_NAME),
                            "access": g.access.id(),
                            "share": g.share,
                        })
                    })
                })
                .collect();
            Ok(json!({"server": server, "file": file, "share": share, "grants": grants}))
        }
        _ => Err(bad(cmd, "the server answered something else")),
    }
}

fn access(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "collab.access";
    let (server, file) = file_of(s, CMD, p)?;
    match access_json(s, CMD, &server, &file) {
        // A server that doesn't let people in by name (or names nobody here) is no failure: there
        // is just no one to show.
        Err(EngineError::Other(reason)) => Ok(json!({"server": server, "file": file, "available": false, "reason": reason})),
        other => other.map(|mut v| {
            v["available"] = json!(true);
            v
        }),
    }
}

fn set_access(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "collab.setAccess";
    let (server, file) = file_of(s, CMD, p)?;
    let who = who_param(CMD, p)?;
    let access = match req_string(CMD, p, "access")?.trim() {
        "none" => None,
        a => Some(Access::parse(a).ok_or_else(|| bad(CMD, "`access` must be edit, comment, view or none"))?),
    };
    let share = p.get("share").and_then(Value::as_bool).unwrap_or(false);
    match ask(s, CMD, &server, Admin::SetAccess { file: file.clone(), who, access, share })? {
        AdminReply::Done => access_json(s, CMD, &server, &file),
        _ => Err(bad(CMD, "the server answered something else")),
    }
}

fn directory(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "collab.directory";
    let server = server_of(s, CMD, p)?;
    match ask(s, CMD, &server, Admin::Directory)? {
        AdminReply::Directory { people, groups } => Ok(json!({
            "server": server,
            "people": people.iter().take(2_000).map(|k| json!({"user": clean(&k.user, MAX_NAME), "name": clean(&k.name, MAX_NAME), "seen": k.seen})).collect::<Vec<_>>(),
            "groups": groups.iter().take(500).map(|g| clean(g, MAX_NAME)).collect::<Vec<_>>(),
        })),
        _ => Err(bad(CMD, "the server answered something else")),
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        spec!(
            "collab.whoami",
            "Who am I on server",
            "{server? (default: the open file's)} → {server, user, name, groups, admin (may manage every file)}: who the server's sign-in proxy says you are; refused when it names nobody (no sign-in in front, or a server that doesn't let people in by name)",
            false,
            whoami
        ),
        spec!(
            "collab.access",
            "Who has access",
            "{server?, file? (default: the open file's)} → {server, file, available (false, with `reason`: the server doesn't let people in by name, names nobody here, or you aren't let into the file), share (you may change who is let in), grants: [{who (user:<name> or group:<name>), kind: user|group, id, name (shown name of a person the server has seen signed in, or empty), access: edit|comment|view, share (they may let others in)}]}: on a server that lets people in by name, for someone let into the file",
            false,
            access
        ),
        spec!(
            "collab.setAccess",
            "Set access",
            "{server?, file? (default: the open file's), who (a user name, user:<name> or group:<name>), access: edit|comment|view|none (none: no longer let in), share? (they may let others in too; default false)} → the file's access as `collab.access` gives it: for someone who may share the file. Taking access away, or lowering it, disconnects whoever is in with more",
            false,
            set_access
        ),
        spec!(
            "collab.directory",
            "People on server",
            "{server? (default: the open file's)} → {server, people: [{user, name, seen (seconds since 1970)}] (most recently seen first), groups}: the people the server has seen signed in and their groups, to pick from when letting someone in",
            false,
            directory
        ),
    ]
}
