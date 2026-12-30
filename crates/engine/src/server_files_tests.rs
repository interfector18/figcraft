//! A server's files managed with its key (#2496): `collab.serverFiles` lists every file the
//! server keeps, those published with the key included, and `collab.manageFile` with the key
//! removes one; both go as the server's operator, with no owner token. Without the key they go
//! as whoever the server's sign-in names, which it lets do the same when they are its admins.

use figcraft_collab::message::{Admin, OwnedFile};
use serde_json::json;

use crate::online_tests::{SERVER, session};

const KEYED: &str = "wss://share.example/?key=ServerKey";

#[test]
fn the_server_key_lists_and_removes_any_file() {
    let (mut s, script) = session();
    script.lock().unwrap().files.push(("k1".into(), OwnedFile { name: "Keyed".into(), links: vec![], expires: None }));

    let listed = s.execute("collab.serverFiles", &json!({"server": SERVER, "key": "ServerKey"})).unwrap();
    assert_eq!(listed["files"][0]["file"], "k1");
    assert_eq!(listed["files"][0]["name"], "Keyed");
    let asked = script.lock().unwrap().hosting.last().cloned().unwrap();
    assert_eq!((asked.0.as_str(), asked.2.as_str(), asked.3), (KEYED, "", Some(Admin::Files)), "as the operator: the key, no owner token");

    // The key in the address does the same; a file no record of this computer names is removed.
    let done = s.execute("collab.manageFile", &json!({"server": KEYED, "file": "k1", "action": "remove"})).unwrap();
    assert_eq!(done, json!({"done": true}));
    let asked = script.lock().unwrap().hosting.last().cloned().unwrap();
    assert_eq!((asked.0.as_str(), asked.2.as_str(), asked.3), (KEYED, "", Some(Admin::Remove { file: "k1".into() })));
    assert!(script.lock().unwrap().files.is_empty());

    // Without the key or a record, the owner token is still needed.
    let e = s.execute("collab.manageFile", &json!({"server": SERVER, "file": "k1", "action": "remove"})).unwrap_err().to_string();
    assert!(e.contains("`owner` is missing"), "{e}");
}

#[test]
fn signed_in_without_the_key_the_server_decides() {
    let (mut s, script) = session();
    script.lock().unwrap().files.push(("k1".into(), OwnedFile { name: "Signed".into(), links: vec![], expires: None }));

    let listed = s.execute("collab.serverFiles", &json!({"server": SERVER})).unwrap();
    assert_eq!(listed["files"][0]["name"], "Signed");
    let asked = script.lock().unwrap().hosting.last().cloned().unwrap();
    assert_eq!((asked.0.as_str(), asked.2.as_str(), asked.3), (SERVER, "", Some(Admin::Files)), "no key, no owner token");

    // `signedIn` removes a file no record of this computer names, with no owner token.
    let done = s.execute("collab.manageFile", &json!({"server": SERVER, "file": "k1", "action": "remove", "signedIn": true})).unwrap();
    assert_eq!(done, json!({"done": true}));
    let asked = script.lock().unwrap().hosting.last().cloned().unwrap();
    assert_eq!((asked.0.as_str(), asked.2.as_str(), asked.3), (SERVER, "", Some(Admin::Remove { file: "k1".into() })));

    // `signedIn` still needs the server.
    let e = s.execute("collab.manageFile", &json!({"file": "k1", "action": "remove", "signedIn": true})).unwrap_err().to_string();
    assert!(e.contains("server"), "{e}");
}
