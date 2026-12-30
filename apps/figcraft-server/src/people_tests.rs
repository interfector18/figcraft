//! Letting people into files by name (`people_access`) behind a sign-in proxy: each person's team
//! list has only the files they or their groups are let into, with that access; the file's team
//! link of that access joins only for them; taking someone's access away ends their session.

use std::net::SocketAddr;

use figcraft_collab::message::{self, Access, Admin, AdminReply, ClientMsg, Hello, OpenHosting, PROTOCOL, ResolveTeam, ServerMsg};

use crate::cli::{self, Cli, Command};
use crate::config::Config;
use crate::store::people::NOT_LET_IN;
use crate::test_util::{Raw, TempDir, config, publish, session};

fn signed_in(user: &str, groups: &str) -> Vec<(&'static str, String)> {
    let mut h = vec![("Remote-User", user.to_string())];
    if !groups.is_empty() {
        h.push(("Remote-Groups", groups.to_string()));
    }
    h
}

fn connect(addr: SocketAddr, headers: &[(&'static str, String)]) -> Raw {
    let h: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    Raw::connect_with(addr, &h)
}

/// The files on `who`'s team list, with their access.
fn list(addr: SocketAddr, who: &[(&'static str, String)]) -> Vec<(String, Access)> {
    let mut raw = connect(addr, who);
    raw.send(&ClientMsg::OpenHosting(OpenHosting { protocol: PROTOCOL, client_version: "test".into(), file: String::new(), owner: String::new() }));
    assert!(matches!(raw.next(), ServerMsg::Hosting(_)));
    raw.send(&ClientMsg::Admin(Admin::Team));
    match raw.next() {
        ServerMsg::Admin(r) => match *r {
            AdminReply::Team { files, .. } => files.into_iter().map(|f| (f.file.id, f.access)).collect(),
            other => panic!("not a team list: {other:?}"),
        },
        other => panic!("answered {other:?}"),
    }
}

/// The token of the team link `who` is handed for `file`.
fn resolve(addr: SocketAddr, who: &[(&'static str, String)], file: &str) -> Result<String, String> {
    let mut raw = connect(addr, who);
    raw.send(&ClientMsg::ResolveTeam(ResolveTeam { protocol: PROTOCOL, client_version: "test".into(), file: file.into() }));
    match raw.next() {
        ServerMsg::Resolved { token, .. } => Ok(token),
        ServerMsg::Refused { reason } => Err(reason),
        other => panic!("answered {other:?}"),
    }
}

/// `who` joins `file` with `token`: the connection and its access, or why not.
fn enter(addr: SocketAddr, who: &[(&'static str, String)], file: &str, token: &str) -> Result<(Raw, Access), String> {
    let mut raw = connect(addr, who);
    let hello = Hello {
        protocol: PROTOCOL,
        file: file.into(),
        token: token.into(),
        name: String::new(),
        color: String::new(),
        client_version: message::client_version(),
        resume: None,
    };
    raw.send(&ClientMsg::Hello(hello));
    match raw.next() {
        ServerMsg::Welcome { access, .. } => Ok((raw, access)),
        ServerMsg::Refused { reason } => Err(reason),
        other => panic!("answered {other:?}"),
    }
}

/// Why `who` can't join `file` with `token`.
fn refused(addr: SocketAddr, who: &[(&'static str, String)], file: &str, token: &str) -> String {
    match enter(addr, who, file, token) {
        Ok(_) => panic!("let in"),
        Err(why) => why,
    }
}

fn cli(cfg: &Config, command: Command) -> Result<String, String> {
    cli::run(&Cli { config: cfg.clone(), command })
}

fn grant(cfg: &Config, file: &str, who: &str, access: Option<Access>) {
    cli(cfg, Command::Grant { file: file.into(), who: who.into(), access, share: false }).unwrap();
}

#[test]
fn people_see_and_open_only_the_files_they_are_let_into() {
    let dir = TempDir::new("people");
    let mut c = config(dir.path());
    c.trusted_proxy = Some("127.0.0.1".into());
    c.trust_remote_user = true;
    c.people_access = true;
    let mut server = crate::start(&c).unwrap();
    let addr = server.addr();
    let mut ada = session("Ada");
    let file = publish(&mut ada, dir.path(), addr).file;
    let other = publish(&mut session("Ada"), dir.path(), addr).file;
    grant(&c, &file, "user:bea", Some(Access::Edit));
    grant(&c, &file, "group:clients", Some(Access::View));
    let (bea, gus, cy) = (signed_in("bea", ""), signed_in("gus", "staff, clients"), signed_in("cy", "staff"));

    // Each list has only what that person, or a group of theirs, is let into.
    assert_eq!(list(addr, &bea), vec![(file.clone(), Access::Edit)]);
    assert_eq!(list(addr, &gus), vec![(file.clone(), Access::View)]);
    assert!(list(addr, &cy).is_empty());
    assert!(list(addr, &[]).is_empty(), "nobody named, nothing listed");
    assert!(!list(addr, &bea).iter().any(|(f, _)| *f == other));

    // The link each is handed joins with their access, and only for them.
    let edit = resolve(addr, &bea, &file).unwrap();
    let view = resolve(addr, &gus, &file).unwrap();
    assert_ne!(edit, view);
    assert_eq!(resolve(addr, &cy, &file).unwrap_err(), NOT_LET_IN);
    assert_eq!(resolve(addr, &bea, &other).unwrap_err(), NOT_LET_IN);
    let (mut bea_in, access) = enter(addr, &bea, &file, &edit).unwrap();
    assert_eq!(access, Access::Edit);
    assert_eq!(enter(addr, &gus, &file, &view).unwrap().1, Access::View);
    assert_eq!(refused(addr, &gus, &file, &edit), NOT_LET_IN, "a view grant doesn't open the edit link");
    assert_eq!(refused(addr, &cy, &file, &view), NOT_LET_IN);
    assert_eq!(refused(addr, &[], &file, &edit), NOT_LET_IN);

    // Taking access away disconnects them, and the list and links follow.
    grant(&c, &file, "user:bea", None);
    assert!(bea_in.closed_within(std::time::Duration::from_secs(5)));
    assert!(list(addr, &bea).is_empty());
    assert_eq!(resolve(addr, &bea, &file).unwrap_err(), NOT_LET_IN);
    refused(addr, &bea, &file, &edit);
    assert_eq!(cli(&c, Command::People { file: file.clone() }).unwrap(), "group:clients\tview\n");
    server.stop();
}

#[test]
fn letting_people_in_by_name_needs_the_sign_in_proxy_and_no_team_list() {
    let dir = TempDir::new("people-check");
    let mut c = config(dir.path());
    c.people_access = true;
    assert!(c.check().is_err());
    c.trusted_proxy = Some("127.0.0.1".into());
    c.trust_remote_user = true;
    assert!(c.check().is_ok());
    c.team_files = "view".into();
    assert!(c.check().is_err());
}
