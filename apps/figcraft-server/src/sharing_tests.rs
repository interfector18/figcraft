//! Sharing from the app on a server that lets people in by name: a signed-in person publishes
//! without the key and may let others in; someone let in without `share` sees who else is but
//! can't change it; the `people_admins` group manages every file; the server remembers who it saw
//! and tells each person who they are.

use std::net::SocketAddr;

use figcraft_collab::message::{Access, AccessGrant, Admin, AdminReply, ClientMsg, OpenHosting, PROTOCOL, ServerMsg};

use crate::cli::{self, Cli, Command};
use crate::config::Config;
use crate::store::people::{NOT_LET_IN, NOT_SHARER};
use crate::test_util::{Raw, TempDir, config, snapshot};

fn person(user: &str, name: &str, groups: &str) -> Vec<(&'static str, String)> {
    let mut h = vec![("Remote-User", user.to_string()), ("Remote-Name", name.to_string())];
    if !groups.is_empty() {
        h.push(("Remote-Groups", groups.to_string()));
    }
    h
}

/// A hosting connection for `who` (no file named).
fn hosting(addr: SocketAddr, who: &[(&'static str, String)]) -> Raw {
    let h: Vec<(&str, &str)> = who.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let mut raw = Raw::connect_with(addr, &h);
    raw.send(&ClientMsg::OpenHosting(OpenHosting { protocol: PROTOCOL, client_version: "test".into(), file: String::new(), owner: String::new() }));
    assert!(matches!(raw.next(), ServerMsg::Hosting(_)));
    raw
}

fn ask(raw: &mut Raw, req: Admin) -> AdminReply {
    raw.send(&ClientMsg::Admin(req));
    match raw.next() {
        ServerMsg::Admin(r) => *r,
        other => panic!("answered {other:?}"),
    }
}

fn failed(reply: AdminReply) -> String {
    match reply {
        AdminReply::Failed { reason } => reason,
        other => panic!("not refused: {other:?}"),
    }
}

fn grants(reply: AdminReply) -> (bool, Vec<AccessGrant>) {
    match reply {
        AdminReply::Access { share, grants } => (share, grants),
        other => panic!("not an access list: {other:?}"),
    }
}

fn set(file: &str, who: &str, access: Option<Access>, share: bool) -> Admin {
    Admin::SetAccess { file: file.into(), who: who.into(), access, share }
}

fn people_config(dir: &std::path::Path) -> Config {
    let mut c = config(dir);
    c.trusted_proxy = Some("127.0.0.1".into());
    c.trust_remote_user = true;
    c.people_access = true;
    c.people_admins = "admins".into();
    c
}

#[test]
fn signed_in_people_publish_and_let_others_in() {
    let dir = TempDir::new("sharing");
    let c = people_config(dir.path());
    let mut server = crate::start(&c).unwrap();
    let addr = server.addr();
    let (ada, bea, cy) = (person("ada", "Ada L", ""), person("bea", "Bea", "staff"), person("cy", "Cy", ""));

    // Ada publishes without the key and is let in, with edit access, to share it.
    let mut a = hosting(addr, &ada);
    let file = match ask(&mut a, Admin::Publish { name: "Plan".into(), snapshot: snapshot("Plan") }) {
        AdminReply::Hosted { file, .. } => file.id,
        other => panic!("not published: {other:?}"),
    };
    let (share, list) = grants(ask(&mut a, Admin::Access { file: file.clone() }));
    assert!(share);
    assert_eq!(list, vec![AccessGrant { who: "user:ada".into(), access: Access::Edit, share: true, name: "Ada L".into() }]);

    // Someone not let in learns nothing about the file and can't let themselves in.
    let mut b = hosting(addr, &bea);
    assert_eq!(failed(ask(&mut b, Admin::Access { file: file.clone() })), NOT_LET_IN);
    assert_eq!(failed(ask(&mut b, set(&file, "user:bea", Some(Access::Edit), true))), NOT_LET_IN);

    // Ada lets Bea's group comment; Bea sees who is let in but can't change it.
    assert_eq!(ask(&mut a, set(&file, "group:staff", Some(Access::Comment), false)), AdminReply::Done);
    let (share, list) = grants(ask(&mut b, Admin::Access { file: file.clone() }));
    assert!(!share);
    assert_eq!(list.len(), 2);
    assert_eq!(failed(ask(&mut b, set(&file, "user:cy", Some(Access::View), false))), NOT_SHARER);

    // Letting Bea share lets her let Cy in; taking it away stops her again.
    assert_eq!(ask(&mut a, set(&file, "user:bea", Some(Access::Edit), true)), AdminReply::Done);
    assert_eq!(ask(&mut b, set(&file, "user:cy", Some(Access::View), false)), AdminReply::Done);
    assert_eq!(ask(&mut a, set(&file, "user:bea", None, true)), AdminReply::Done);
    assert_eq!(failed(ask(&mut b, set(&file, "user:cy", None, false))), NOT_SHARER);
    let cli = cli::run(&Cli { config: c.clone(), command: Command::People { file: file.clone() } }).unwrap();
    assert_eq!(cli, "user:ada\tedit\tshare\ngroup:staff\tcomment\nuser:cy\tview\n");

    // Everyone signed in is remembered, with their groups, for picking.
    let mut y = hosting(addr, &cy);
    match ask(&mut y, Admin::Directory) {
        AdminReply::Directory { people, groups } => {
            let mut users: Vec<_> = people.iter().map(|p| p.user.as_str()).collect();
            users.sort_unstable();
            assert_eq!(users, ["ada", "bea", "cy"]);
            assert_eq!(groups, ["staff"]);
        }
        other => panic!("no directory: {other:?}"),
    }
    assert_eq!(ask(&mut y, Admin::Whoami), AdminReply::You { user: "cy".into(), name: "Cy".into(), groups: vec![], admin: false });
    // Nobody named gets nothing of this.
    let mut anon = hosting(addr, &[]);
    failed(ask(&mut anon, Admin::Directory));
    failed(ask(&mut anon, Admin::Whoami));
    server.stop();
}

#[test]
fn admins_manage_every_file_and_the_server() {
    let dir = TempDir::new("sharing-admin");
    let c = people_config(dir.path());
    let mut server = crate::start(&c).unwrap();
    let addr = server.addr();
    let mut a = hosting(addr, &person("ada", "Ada", ""));
    let file = match ask(&mut a, Admin::Publish { name: "Plan".into(), snapshot: snapshot("Plan") }) {
        AdminReply::Hosted { file, .. } => file.id,
        other => panic!("not published: {other:?}"),
    };
    let mut boss = hosting(addr, &person("deb", "Deb", "admins"));
    assert!(matches!(ask(&mut boss, Admin::Whoami), AdminReply::You { admin: true, .. }));
    assert!(grants(ask(&mut boss, Admin::Access { file: file.clone() })).0);
    assert_eq!(ask(&mut boss, set(&file, "user:eve", Some(Access::View), false)), AdminReply::Done);
    assert!(matches!(ask(&mut boss, Admin::Files), AdminReply::Files(f) if f.len() == 1));
    // Ada, not an admin, can't do what takes the key.
    failed(ask(&mut a, Admin::Files));
    assert_eq!(ask(&mut boss, Admin::Remove { file: file.clone() }), AdminReply::Done);
    server.stop();
}

#[test]
fn people_admins_needs_people_access() {
    let dir = TempDir::new("sharing-check");
    let mut c = people_config(dir.path());
    assert!(c.check().is_ok());
    c.people_access = false;
    assert!(c.check().is_err());
}
