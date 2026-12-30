//! Home ▸ Online ▸ Files on a server… (#2496): with the key of a server you run, every file it
//! keeps (`collab.serverFiles`), those published with the key included, each with Remove from
//! server…, which asks first in the section's own confirmation and then deletes the file as the
//! server's operator (`collab.manageFile` with the key). The key stays in this window only: it is
//! never saved, and goes nowhere but its server.
//!
//! On a server that lets people in by name, its admins (the server's `people_admins` group, as its
//! sign-in names them) need no key: the window lists the files as soon as it opens, removes them
//! with `signedIn`, and each file's People… shows who is let in, with the Share popover's editor.

use egui::{Id, Ui};
use figcraft_engine::live::with_key;
use serde_json::{Value, json};

use crate::FigApp;
use crate::a11y;
use crate::i18n::{tr, trf};
use crate::live::people::{self, PeoplePane, Slot};
use crate::theme::{Tokens, semibold};
use crate::widgets;

const LIST: &str = "collab.serverFiles";

/// The window's width, and that of a file's People… beside it.
const W: f32 = 420.0;
const PEOPLE_W: f32 = 320.0;

/// How far from the middle a window sits while People… is open, the two side by side: half of
/// the other one's width with its padding, and of the gap between them.
fn beside(other: f32) -> f32 {
    (other + 2.0 * 20.0 + 12.0) / 2.0
}

/// The Files on a server window (open when `Some`).
#[derive(Default)]
pub struct ServerFiles {
    pub server: String,
    key: String,
    /// What the server listed (`collab.serverFiles`' files), once asked.
    files: Option<Vec<Value>>,
    /// The keyboard goes to the address field on the next frame.
    focus: bool,
    /// Your name, when the server's sign-in names you one of its admins: no key is needed.
    signed_in: Option<String>,
    /// The files are asked for on the next frame.
    ask: bool,
    /// The people let into one of the files, while its People… is open.
    pub people: Option<PeoplePane>,
}

/// Open the window on the server in Preferences, with the key entered for it in Share, if any;
/// signed in as one of the server's admins, it lists the files at once.
pub fn open(app: &mut FigApp) {
    let server = app.session.prefs.publish_server.trim().to_string();
    let key = app.ui.live.share_key.as_ref().filter(|(at, _)| *at == server).map(|(_, k)| k.clone()).unwrap_or_default();
    let admin =
        app.session.team().filter(|t| figcraft_engine::online::same_server(&t.server, &server)).and_then(|t| t.me.clone()).filter(|m| m.admin);
    let signed_in = admin.map(|m| if m.name.is_empty() { m.user } else { m.name });
    let ask = signed_in.is_some();
    app.ui.online.server_files = Some(ServerFiles { server, key, files: None, focus: !ask, signed_in, ask, people: None });
}

/// File `file` was removed from the server: its row goes.
pub fn removed(app: &mut FigApp, file: &str) {
    if let Some(files) = app.ui.online.server_files.as_mut().and_then(|w| w.files.as_mut()) {
        files.retain(|f| f["file"] != file);
    }
}

/// What the user did in the window this frame.
#[derive(Default)]
struct Acts {
    list: bool,
    /// Remove from server… on this file: (id, name).
    remove: Option<(String, String)>,
    /// People… on this file: its id (the one open: closes it).
    people: Option<String>,
}

pub fn dialog(app: &mut FigApp, ctx: &egui::Context) {
    let Some(mut w) = app.ui.online.server_files.take() else { return };
    let t = Tokens::get(ctx);
    let asking = app.session.waiting_for(LIST);
    let mut open = true;
    let mut acts = Acts::default();
    let x = if w.people.is_some() { -beside(PEOPLE_W) } else { 0.0 };
    let win = crate::dialogs::window(tr("Files on a server"), ctx).anchor(egui::Align2::CENTER_CENTER, egui::vec2(x, 0.0));
    win.id(Id::unique("Files on a server")).open(&mut open).show(ctx, |ui| {
        acts = body(ui, &t, &mut w, asking);
    });
    // Escape closes it, unless the removal it asked about is in front.
    open &= app.ui.online.remove.is_some() || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let (server, key) = (w.server.trim().to_string(), w.key.trim().to_string());
    let signed_in = w.signed_in.is_some();
    acts.list |= std::mem::take(&mut w.ask);
    let mut ask_people = false;
    if let Some(file) = acts.people.take() {
        if w.people.as_ref().is_some_and(|p| p.file() == file) {
            w.people = None;
        } else {
            w.people = Some(PeoplePane::new(server.clone(), file));
            ask_people = true;
        }
    }
    if open {
        app.ui.online.server_files = Some(w);
    } else {
        app.cancel_background(LIST);
    }
    if ask_people {
        people::ask_access(app, ctx, Slot::Manage);
    }
    if acts.list && !server.is_empty() && (!key.is_empty() || signed_in) {
        let done: crate::Done = Box::new(|app, _, v| {
            if let Some(w) = app.ui.online.server_files.as_mut() {
                w.files = Some(v["files"].as_array().cloned().unwrap_or_default());
            }
        });
        app.run_background(ctx, LIST, json!({"server": server, "key": key}), done);
    }
    if let Some((file, name)) = acts.remove {
        let at = if key.is_empty() && signed_in { server } else { with_key(&server, &key) };
        app.ui.online.remove = Some((at, file, name, signed_in && key.is_empty()));
    }
}

/// The window's content; the open file's People… is drawn by [`dialog`] after it, as it needs the app.
fn body(ui: &mut Ui, t: &Tokens, w: &mut ServerFiles, asking: bool) -> Acts {
    let mut acts = Acts::default();
    ui.set_width(W);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    if let Some(name) = &w.signed_in {
        widgets::label(
            ui,
            &trf("Signed in as {name}, an admin of this server: every file on it, and who is let into each.", &[("name", name)]),
            t.text_secondary,
        );
        widgets::label(ui, figcraft_engine::online::server_host(&w.server), t.text);
        let ready = !asking;
        acts.list = widgets::button(ui, tr("Show files"), false, ready).clicked() && ready;
        if asking {
            widgets::label(ui, tr("Asking the server…"), t.text_secondary);
        }
        files(ui, t, w, &mut acts);
        return acts;
    }
    widgets::label(
        ui,
        tr(
            "With the key of a server you run, see every file on it, those published with the key included. Stop sharing keeps a file on the server; Remove from server deletes it for everyone.",
        ),
        t.text_secondary,
    );
    widgets::label(ui, tr("Server address"), t.text_secondary);
    let resp = widgets::text_input(ui, Id::unique("server_files_server"), &mut w.server, W, "wss://server/");
    // The address may carry the key: it isn't read out.
    a11y::text(&resp, tr("Server address"), "");
    if std::mem::take(&mut w.focus) {
        resp.request_focus();
    }
    widgets::label(ui, tr("Server key"), t.text_secondary);
    if let Some(key) = widgets::secret_field_named(ui, Id::unique("server_files_key"), &w.key, W, tr("Server key")) {
        w.key = key;
        acts.list = ui.input(|i| i.key_pressed(egui::Key::Enter));
    }
    let ready = !w.server.trim().is_empty() && !w.key.trim().is_empty() && !asking;
    acts.list = (acts.list || widgets::button(ui, tr("Show files"), true, ready).clicked()) && ready;
    if asking {
        widgets::label(ui, tr("Asking the server…"), t.text_secondary);
    }
    files(ui, t, w, &mut acts);
    acts
}

/// The files listed, once asked.
fn files(ui: &mut Ui, t: &Tokens, w: &ServerFiles, acts: &mut Acts) {
    match &w.files {
        Some(files) if files.is_empty() => widgets::label(ui, tr("No files on this server"), t.text_secondary),
        Some(files) => {
            egui::ScrollArea::vertical().id_salt("server_files").max_height(280.0).show(ui, |ui| {
                for f in files {
                    let (remove, people) = row(ui, t, f, w.signed_in.is_some());
                    acts.remove = remove.or(acts.remove.take());
                    acts.people = people.or(acts.people.take());
                }
            });
        }
        None => {}
    }
}

/// One file: its name, who is in it and when it changed, Remove from server… (clicked: its id and
/// name) and, signed in, People… (clicked: its id).
fn row(ui: &mut Ui, t: &Tokens, f: &Value, signed_in: bool) -> (Option<(String, String)>, Option<String>) {
    let (file, name) = (f["file"].as_str().unwrap_or_default(), f["name"].as_str().unwrap_or_default());
    let detail = crate::home::online::activity(f["updated"].as_u64().unwrap_or_default(), f["people"].as_u64().unwrap_or_default());
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(name).font(semibold(12.0)).color(t.text));
            widgets::label(ui, &detail, t.text_secondary);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let remove = widgets::button(ui, tr("Remove from server…"), false, true).clicked().then(|| (file.to_string(), name.to_string()));
            let people = signed_in && widgets::button(ui, tr("People…"), false, true).clicked();
            (remove, people.then(|| file.to_string()))
        })
        .inner
    })
    .inner
}

/// The open file's People…: its own window beside the list (which moves over for it), with the
/// Share popover's editor.
pub fn people_window(app: &mut FigApp, ctx: &egui::Context) {
    let Some(file) = app.ui.online.server_files.as_ref().and_then(|w| w.people.as_ref()).map(|p| p.file().to_string()) else { return };
    let name = app
        .ui
        .online
        .server_files
        .as_ref()
        .and_then(|w| w.files.as_ref())
        .and_then(|f| f.iter().find(|f| f["file"] == file.as_str()))
        .and_then(|f| f["name"].as_str())
        .unwrap_or(&file)
        .to_string();
    let t = Tokens::get(ctx);
    let mut open = true;
    let title = trf("People in {name}", &[("name", &name)]);
    let win = crate::dialogs::window(&title, ctx).anchor(egui::Align2::CENTER_CENTER, egui::vec2(beside(W), 0.0));
    win.id(Id::unique("Server file people")).open(&mut open).show(ctx, |ui| {
        ui.set_width(PEOPLE_W);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        people::editor(app, ui, &t, Slot::Manage);
    });
    if !open && let Some(w) = app.ui.online.server_files.as_mut() {
        w.people = None;
    }
}

/// The window's state for `ui.inspect`: never the key.
pub fn inspect(app: &FigApp) -> Value {
    app.ui.online.server_files.as_ref().map_or(Value::Null, |w| {
        json!({
            "server": figcraft_engine::online::server_host(&w.server),
            "hasKey": !w.key.trim().is_empty(),
            "files": w.files.as_ref().map(|f| f.iter().map(|f| json!({"file": f["file"], "name": f["name"]})).collect::<Vec<_>>()),
            "asking": app.session.waiting_for(LIST),
            "signedIn": w.signed_in.is_some(),
            "people": people::inspect(app, Slot::Manage),
        })
    })
}
