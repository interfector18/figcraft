//! A sign-in proxy in front (`trust_remote_user`): the people it names are shown by that name and
//! can't rename themselves; its headers count only from the trusted proxy with the setting on.

use figcraft_collab::message::{self, ClientMsg, Hello, PROTOCOL, ServerMsg, Signal};
use figcraft_collab_net::Invite;

use crate::test_util::{Raw, TempDir, config, publish, session};

/// A bare client joining `link` as `name`, with `headers` on its request: the names in its welcome
/// (everyone already in, not itself).
fn join(addr: std::net::SocketAddr, link: &str, name: &str, headers: &[(&str, &str)]) -> (Raw, Vec<String>) {
    let inv = Invite::parse(link).unwrap();
    let mut raw = Raw::connect_with(addr, headers);
    let hello = Hello {
        protocol: PROTOCOL,
        file: inv.file,
        token: inv.token,
        name: name.into(),
        color: String::new(),
        client_version: message::client_version(),
        resume: None,
    };
    raw.send(&ClientMsg::Hello(hello));
    let ServerMsg::Welcome { peers, .. } = raw.next() else { panic!("not welcomed") };
    (raw, peers.into_iter().map(|p| p.name).collect())
}

/// Everything `raw` is told until the server has handled what it sent before.
fn settle(raw: &mut Raw) {
    raw.send(&ClientMsg::Ping);
    while !matches!(raw.next(), ServerMsg::Pong) {}
}

#[test]
fn the_sign_in_proxy_names_people_and_they_keep_that_name() {
    let dir = TempDir::new("remote-user");
    let mut c = config(dir.path());
    c.trusted_proxy = Some("127.0.0.1".into());
    c.trust_remote_user = true;
    let mut server = crate::start(&c).unwrap();
    let addr = server.addr();
    let mut ada = session("Ada");
    let file = publish(&mut ada, dir.path(), addr);
    let signed_in = [("Remote-User", "bea"), ("Remote-Name", "Bea Čolić")];
    let (mut bea, _) = join(addr, &file.edit, "Spoof", &signed_in);
    settle(&mut bea);
    // A rename is ignored: the next person in still sees the name the proxy gave.
    bea.send(&ClientMsg::Signal(Signal::name("Mallory")));
    settle(&mut bea);
    let (_, names) = join(addr, &file.edit, "Cy", &[]);
    assert!(names.iter().any(|n| n == "Bea Čolić"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Spoof" || n == "Mallory"), "{names:?}");
    // Without a display name the account name shows.
    let (_dan, _) = join(addr, &file.edit, "Spoof", &[("Remote-User", "dan")]);
    let (_, names) = join(addr, &file.edit, "Cy", &[]);
    assert!(names.iter().any(|n| n == "dan"), "{names:?}");
    server.stop();
    // With the setting off the headers are anyone's to forge: the name the client chose shows.
    c.trust_remote_user = false;
    let mut server = crate::start(&c).unwrap();
    let addr = server.addr();
    let file = publish(&mut ada, dir.path(), addr);
    let (_forger, _) = join(addr, &file.edit, "Spoof", &signed_in);
    let (_, names) = join(addr, &file.edit, "Cy", &[]);
    assert!(names.iter().any(|n| n == "Spoof") && !names.iter().any(|n| n == "Bea Čolić"), "{names:?}");
    server.stop();
}

#[test]
fn believing_the_sign_in_proxy_needs_a_trusted_proxy() {
    let dir = TempDir::new("remote-user-check");
    let mut c = config(dir.path());
    c.trust_remote_user = true;
    assert!(c.check().unwrap_err().contains("trusted_proxy"));
    c.trusted_proxy = Some("127.0.0.1".into());
    assert!(c.check().is_ok());
}
