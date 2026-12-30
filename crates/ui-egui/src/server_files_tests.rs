//! Home ▸ Online ▸ Files on a server… (#2496) against a scripted server: with its key the window
//! lists every file the server keeps, Remove from server… asks first and then removes the file as
//! the server's operator, and the key never shows in `ui.inspect`. Signed in as one of the
//! server's admins, no key is needed, and each file's People… lets people in.

use figcraft_engine::figcraft_collab::message::{Access, Admin};
use serde_json::json;

use crate::live_tests::has_text;
use crate::online_tests::{SERVER, click, harness, open, team_harness, toast};

const KEYED: &str = "wss://share.example/?key=ServerKey";

#[test]
fn a_server_key_lists_every_file_and_removes_one_after_asking() {
    let (mut h, script) = harness(vec![]);
    script.lock().unwrap().files = vec!["k1".into(), "k2".into()];
    h.app.session.prefs.publish_server = SERVER.into();
    let shapes = open(&mut h);

    // Without a key there is nothing to ask with.
    let shapes = click(&mut h, &shapes, "Files on a server…");
    assert!(has_text(&shapes, "Files on a server"));
    assert_eq!(
        h.app.inspect()["online"]["serverFiles"],
        json!({"server": "share.example", "hasKey": false, "files": null, "asking": false, "signedIn": false, "people": null})
    );
    let before = script.lock().unwrap().asked.len();
    click(&mut h, &shapes, "Show files");
    assert_eq!(script.lock().unwrap().asked.len(), before, "Show files is off without the key");

    // The key entered for this server in Share fills it in.
    h.app.ui.online.server_files = None;
    h.app.ui.live.share_key = Some((SERVER.into(), "ServerKey".into()));
    crate::home::server_files::open(&mut h.app);
    let shapes = h.frames(2);
    let shapes = click(&mut h, &shapes, "Show files");
    assert_eq!(script.lock().unwrap().asked.last().cloned(), Some((KEYED.to_string(), Some(Admin::Files))));
    assert!(has_text(&shapes, "File k1") && has_text(&shapes, "File k2"), "every file is listed");
    assert!(has_text(&shapes, "Changed 2026-10-12"));

    // Remove from server… asks first, naming the file and the server.
    let shapes = click(&mut h, &shapes, "Remove from server…");
    assert!(has_text(&shapes, "Remove File k1 from share.example?"));
    assert_eq!(script.lock().unwrap().files.len(), 2, "nothing is removed before the answer");
    click(&mut h, &shapes, "Remove");
    assert_eq!(script.lock().unwrap().asked.last().cloned(), Some((KEYED.to_string(), Some(Admin::Remove { file: "k1".into() }))));
    assert_eq!(script.lock().unwrap().files, ["k2"]);
    assert_eq!(toast(&h), "File k1 was removed from the server");
    let inspect = h.app.inspect();
    assert_eq!(inspect["online"]["serverFiles"]["files"], json!([{"file": "k2", "name": "File k2"}]), "its row goes");
    assert!(!inspect.to_string().contains("ServerKey"), "the key never shows");
}

#[test]
fn an_admin_signed_in_needs_no_key_and_lets_people_into_any_file() {
    let (mut h, script) = team_harness(Some((String::new(), vec![])));
    {
        let mut s = script.lock().unwrap();
        s.me = Some(("deus".into(), "Deus".into()));
        s.admin = true;
        s.files = vec!["k1".into()];
    }
    let shapes = open(&mut h);
    assert_eq!(h.app.inspect()["online"]["team"]["me"]["admin"], true);

    // The files show at once, asked with no key.
    click(&mut h, &shapes, "Files on a server…");
    let shapes = h.frames(3);
    assert!(has_text(&shapes, "Signed in as Deus, an admin of this server: every file on it, and who is let into each."));
    assert!(has_text(&shapes, "File k1"), "listed without the key");
    assert!(script.lock().unwrap().asked.contains(&(SERVER.to_string(), Some(Admin::Files))), "asked of the plain address");
    assert_eq!(h.app.inspect()["online"]["serverFiles"]["signedIn"], true);

    // People… opens the file's people; an admin lets someone in.
    let shapes = click(&mut h, &shapes, "People…");
    let shapes = h.frames(2).into_iter().chain(shapes).collect::<Vec<_>>();
    assert!(has_text(&shapes, "People in File k1"));
    assert!(has_text(&shapes, "Nobody is let in by name yet."));
    let people = h.app.inspect()["online"]["serverFiles"]["people"].clone();
    assert_eq!((people["file"].as_str(), people["access"]["share"].as_bool()), (Some("k1"), Some(true)));
    click(&mut h, &shapes, "Add a person or group by name");
    h.frame(vec![egui::Event::Text("bea".into())]);
    let shapes = h.frames(2);
    click(&mut h, &shapes, "Add");
    h.frames(3);
    let grants = script.lock().unwrap().grants.clone();
    assert_eq!(grants.len(), 1);
    assert_eq!((grants[0].who.as_str(), grants[0].access, grants[0].share), ("user:bea", Access::Edit, false));
    assert!(has_text(&h.frames(1), "bea"), "the list shows them");

    // Remove from server… goes as the signed-in admin, with no key (People… closed, as it may cover it).
    let shapes = h.frames(1);
    let shapes = click(&mut h, &shapes, "People…");
    assert!(h.app.inspect()["online"]["serverFiles"]["people"].is_null(), "People… again closes it");
    let shapes = h.frames(2).into_iter().chain(shapes).collect::<Vec<_>>();
    let shapes = click(&mut h, &shapes, "Remove from server…");
    click(&mut h, &shapes, "Remove");
    assert_eq!(script.lock().unwrap().asked.last().cloned(), Some((SERVER.to_string(), Some(Admin::Remove { file: "k1".into() }))));
    assert!(script.lock().unwrap().files.is_empty());
}
