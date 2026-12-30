//! The Share popover's "People with access", for a file on a server that lets people in by name
//! behind a sign-in (`people_access`): who is let into the open file (`collab.access`), and, for
//! someone who may share it, letting people and groups in, changing what they may do, and taking
//! them out (`collab.setAccess`), with the people the server has seen signed in to pick from
//! (`collab.directory`). On any other server the section stays away.
//!
//! No menus inside the popover (one would close it): a person's row opens its controls in place.
//!
//! On such a server the app also takes your name from the sign-in (`collab.whoami`): it becomes
//! the name your comments are signed with, as the server already shows you to the others.
//!
//! The same editor shows in Home ▸ Online ▸ Files on a server…, for a server's admins, on any file
//! of the server ([`Slot::Manage`]).

use egui::{Align2, Sense, Ui, vec2};
use serde_json::{Value, json};

use crate::FigApp;
use crate::i18n::{tr, tr_noop, trf};
use crate::theme::{Tokens, regular, semibold};
use crate::widgets;

const ACCESS: &str = "collab.access";
const SET: &str = "collab.setAccess";
const DIRECTORY: &str = "collab.directory";
const WHOAMI: &str = "collab.whoami";

/// Most suggestions shown under the field.
const SUGGESTIONS: usize = 5;

/// What can be given, least first, as the section offers it.
const LEVELS: [(&str, &str); 3] = [("view", tr_noop("View")), ("comment", tr_noop("Comment")), ("edit", tr_noop("Edit"))];

/// Where an editor's state is kept: the Share popover's, or the Files on a server window's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Share,
    Manage,
}

fn pane(app: &FigApp, slot: Slot) -> Option<&PeoplePane> {
    match slot {
        Slot::Share => app.ui.live.people.as_ref(),
        Slot::Manage => app.ui.online.server_files.as_ref().and_then(|w| w.people.as_ref()),
    }
}

fn pane_mut(app: &mut FigApp, slot: Slot) -> Option<&mut PeoplePane> {
    match slot {
        Slot::Share => app.ui.live.people.as_mut(),
        Slot::Manage => app.ui.online.server_files.as_mut().and_then(|w| w.people.as_mut()),
    }
}

/// The section's state, for one file of one server.
#[derive(Default)]
pub struct PeoplePane {
    server: String,
    file: String,
    /// `collab.access`'s answer, once it came.
    access: Option<Value>,
    /// `collab.directory`'s answer, once asked (only for someone who may share).
    directory: Option<Value>,
    /// The person or group whose controls are open (`user:…`/`group:…`).
    open: Option<String>,
    /// The add field, the access to give and whether they may share too.
    typed: String,
    level: usize,
    share: bool,
    /// Your name was asked of the sign-in.
    named: bool,
}

impl PeoplePane {
    pub fn new(server: String, file: String) -> Self {
        Self { server, file, level: 2, ..Self::default() }
    }

    fn params(&self) -> Value {
        json!({"server": self.server, "file": self.file})
    }

    /// The file whose people this is.
    pub fn file(&self) -> &str {
        &self.file
    }
}

/// Ask the server who is let into the pane's file (its answer replaces the list).
pub fn ask_access(app: &mut FigApp, ctx: &egui::Context, slot: Slot) {
    let Some(p) = pane(app, slot) else { return };
    let params = p.params();
    let done: crate::Done = Box::new(move |app, _, v| {
        if let Some(p) = pane_mut(app, slot).filter(|p| v["file"] == p.file.as_str()) {
            p.access = Some(v);
        }
    });
    app.run_background(ctx, ACCESS, params, done);
}

/// Take your name from the sign-in: comments are signed with it.
fn ask_name(app: &mut FigApp, ctx: &egui::Context) {
    let Some(p) = app.ui.live.people.as_ref() else { return };
    let params = json!({"server": p.server});
    let done: crate::Done = Box::new(|app, _, v| {
        let name = v["name"].as_str().filter(|n| !n.is_empty()).or_else(|| v["user"].as_str()).unwrap_or_default().to_string();
        if !name.is_empty() && name != figcraft_engine::live::display_name(&app.session.prefs) {
            app.run("pref.userName", json!({"name": name}));
            app.save_prefs();
        }
    });
    app.run_background(ctx, WHOAMI, params, done);
}

fn ask_directory(app: &mut FigApp, ctx: &egui::Context, slot: Slot) {
    let Some(p) = pane_mut(app, slot) else { return };
    p.directory = Some(Value::Null);
    let params = json!({"server": p.server});
    let done: crate::Done = Box::new(move |app, _, v| {
        if let Some(p) = pane_mut(app, slot) {
            p.directory = Some(v);
        }
    });
    app.run_background(ctx, DIRECTORY, params, done);
}

/// Let `who` in with `access` (`none`: no longer), `share`: they may let others in.
fn set(app: &mut FigApp, ctx: &egui::Context, slot: Slot, who: &str, access: &str, share: bool) {
    let Some(p) = pane(app, slot) else { return };
    let mut params = p.params();
    params["who"] = json!(who);
    params["access"] = json!(access);
    params["share"] = json!(share);
    let done: crate::Done = Box::new(move |app, _, v| {
        if let Some(p) = pane_mut(app, slot).filter(|p| v["file"] == p.file.as_str()) {
            let mut v = v;
            v["available"] = json!(true);
            p.access = Some(v);
        }
    });
    app.run_background(ctx, SET, params, done);
}

/// What a grant lets them do, as the section says it.
fn level_label(access: &str, share: bool) -> String {
    let what = match access {
        "edit" => tr("Can edit"),
        "comment" => tr("Can comment"),
        _ => tr("Can view"),
    };
    if share { trf("{what}, can share", &[("what", &what)]) } else { what.to_string() }
}

/// A grant's line: its shown name, and what it is (`user`, a group).
fn grant_lines(g: &Value) -> (String, String) {
    let id = g["id"].as_str().unwrap_or_default();
    let name = g["name"].as_str().unwrap_or_default();
    if g["kind"] == "group" {
        return (id.to_string(), tr("Group").to_string());
    }
    if name.is_empty() || name == id { (id.to_string(), String::new()) } else { (name.to_string(), id.to_string()) }
}

/// The section, drawn into the Share popover.
pub fn section(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let Some((server, file)) = figcraft_engine::people::session_file(&app.session) else {
        app.ui.live.people = None;
        return;
    };
    let ctx = ui.ctx().clone();
    if app.ui.live.people.as_ref().is_none_or(|p| p.server != server || p.file != file) {
        app.ui.live.people = Some(PeoplePane::new(server, file));
        ask_access(app, &ctx, Slot::Share);
    }
    let Some(access) = app.ui.live.people.as_ref().and_then(|p| p.access.clone()) else { return };
    if access["available"] != true {
        return;
    }
    if app.ui.live.people.as_ref().is_some_and(|p| !p.named) {
        if let Some(p) = app.ui.live.people.as_mut() {
            p.named = true;
        }
        ask_name(app, &ctx);
    }
    ui.separator();
    ui.label(egui::RichText::new(tr("People with access")).font(semibold(12.0)));
    editor(app, ui, t, Slot::Share);
}

/// Who is let into the slot's file, and for someone who may share it, the controls to change it:
/// once the server answered (else the reason it gave, in [`Slot::Manage`]).
pub fn editor(app: &mut FigApp, ui: &mut Ui, t: &Tokens, slot: Slot) {
    let ctx = ui.ctx().clone();
    let Some(access) = pane(app, slot).and_then(|p| p.access.clone()) else {
        widgets::label(ui, tr("Asking the server…"), t.text_secondary);
        return;
    };
    if access["available"] != true {
        widgets::label(ui, access["reason"].as_str().unwrap_or_default(), t.text_secondary);
        return;
    }
    let share = access["share"] == true;
    if share && pane(app, slot).is_some_and(|p| p.directory.is_none()) {
        ask_directory(app, &ctx, slot);
    }
    let busy = app.session.waiting_for(SET);
    let grants: Vec<Value> = access["grants"].as_array().cloned().unwrap_or_default();
    if grants.is_empty() {
        widgets::label(ui, tr("Nobody is let in by name yet."), t.text_secondary);
    }
    for g in &grants {
        grant_row(app, ui, t, &ctx, Mode { slot, share, busy }, g);
    }
    if share {
        add_row(app, ui, t, &ctx, slot, &grants, busy);
    } else {
        widgets::label(ui, tr("Only people who can share this file let others in."), t.text_secondary);
    }
}

/// A person or group let in: avatar, name and what they may do; for someone who may share, a click
/// opens the controls to change it.
/// How an editor's rows are drawn this frame: whose they are, whether you may change them, and
/// whether a change is on its way.
#[derive(Clone, Copy)]
struct Mode {
    slot: Slot,
    share: bool,
    busy: bool,
}

fn grant_row(app: &mut FigApp, ui: &mut Ui, t: &Tokens, ctx: &egui::Context, m: Mode, g: &Value) {
    let Mode { slot, share, busy } = m;
    let who = g["who"].as_str().unwrap_or_default().to_string();
    let (title, sub) = grant_lines(g);
    let access = g["access"].as_str().unwrap_or("view").to_string();
    let can_share = g["share"] == true;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), if share { Sense::click() } else { Sense::hover() });
    if resp.hovered() && share {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    let fill = if g["kind"] == "group" { t.accent_strong } else { super::color(&who) };
    super::avatar(ui.painter(), rect.left_center() + vec2(12.0, 0.0), 10.0, &title, fill);
    let text_x = rect.left() + 28.0;
    let right = level_label(&access, can_share);
    ui.painter().text(rect.right_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER, &right, regular(11.0), t.text_secondary);
    let room = (rect.width() - 36.0 - ui.painter().layout_no_wrap(right.clone(), regular(11.0), t.text).size().x).max(40.0);
    let title = widgets::elide_font(ui, &title, room, regular(12.0));
    if sub.is_empty() {
        ui.painter().text(egui::pos2(text_x, rect.center().y), Align2::LEFT_CENTER, title, regular(12.0), t.text);
    } else {
        ui.painter().text(egui::pos2(text_x, rect.center().y - 6.0), Align2::LEFT_CENTER, title, regular(12.0), t.text);
        let sub = widgets::elide_font(ui, &sub, room, regular(10.0));
        ui.painter().text(egui::pos2(text_x, rect.center().y + 7.0), Align2::LEFT_CENTER, sub, regular(10.0), t.text_secondary);
    }
    let resp = resp.on_hover_text(&who);
    if resp.clicked()
        && let Some(p) = pane_mut(app, slot)
    {
        p.open = if p.open.as_deref() == Some(who.as_str()) { None } else { Some(who.clone()) };
    }
    if !share || pane(app, slot).and_then(|p| p.open.as_deref()) != Some(who.as_str()) {
        return;
    }
    // The open row's controls: what they may do, whether they may share, take them out.
    let labels: Vec<&str> = LEVELS.iter().map(|(_, l)| tr(l)).collect();
    let at = LEVELS.iter().position(|(a, _)| *a == access).unwrap_or(0);
    ui.horizontal(|ui| {
        ui.add_space(28.0);
        if let Some(i) = widgets::segmented_text(ui, &labels, at).filter(|i| *i != at && !busy)
            && let Some((a, _)) = LEVELS.get(i)
        {
            set(app, ctx, slot, &who, a, can_share);
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(28.0);
        let mut on = can_share;
        if ui.add_enabled(!busy, egui::Checkbox::new(&mut on, tr("Can share"))).changed() {
            set(app, ctx, slot, &who, &access, on);
        }
        if widgets::button(ui, tr("Remove"), false, !busy).clicked() {
            set(app, ctx, slot, &who, "none", false);
            if let Some(p) = pane_mut(app, slot) {
                p.open = None;
            }
        }
    });
}

/// Who the typed text could be: people the server saw signed in and their groups, not let in yet.
fn suggestions(directory: &Value, typed: &str, grants: &[Value]) -> Vec<(String, String, String)> {
    let q = typed.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let taken = |who: &str| grants.iter().any(|g| g["who"] == who);
    let people = directory["people"].as_array().into_iter().flatten().filter_map(|p| {
        let (user, name) = (p["user"].as_str()?, p["name"].as_str().unwrap_or_default());
        let who = format!("user:{user}");
        (!taken(&who) && (user.to_lowercase().contains(&q) || name.to_lowercase().contains(&q))).then(|| {
            let shown = if name.is_empty() { user.to_string() } else { name.to_string() };
            (who, shown, user.to_string())
        })
    });
    let groups = directory["groups"].as_array().into_iter().flatten().filter_map(|g| {
        let g = g.as_str()?;
        let who = format!("group:{g}");
        (!taken(&who) && g.to_lowercase().contains(&q)).then(|| (who, g.to_string(), tr("Group").to_string()))
    });
    people.chain(groups).take(SUGGESTIONS).collect()
}

/// The add field with its suggestions, what to give, and Add.
fn add_row(app: &mut FigApp, ui: &mut Ui, t: &Tokens, ctx: &egui::Context, slot: Slot, grants: &[Value], busy: bool) {
    let Some(p) = pane_mut(app, slot) else { return };
    let mut typed = std::mem::take(&mut p.typed);
    let id = egui::Id::unique(if slot == Slot::Share { "share-people-add" } else { "manage-people-add" });
    let field = widgets::text_input(ui, id, &mut typed, ui.available_width(), tr("Add a person or group by name"));
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let directory = p.directory.clone().unwrap_or(Value::Null);
    let mut picked: Option<String> = None;
    for (who, shown, sub) in suggestions(&directory, &typed, grants) {
        let label = if sub.is_empty() || sub == shown { shown } else { format!("{shown} · {sub}") };
        if ui.add(egui::Button::new(egui::RichText::new(label).font(regular(11.0)).color(t.text)).frame(false)).clicked() {
            picked = Some(who);
        }
    }
    let labels: Vec<&str> = LEVELS.iter().map(|(_, l)| tr(l)).collect();
    let (mut level, mut share) = (p.level, p.share);
    ui.horizontal(|ui| {
        if let Some(i) = widgets::segmented_text(ui, &labels, level) {
            level = i;
        }
        ui.checkbox(&mut share, tr("Can share"));
    });
    let add = widgets::button(ui, tr("Add"), true, !busy && !typed.trim().is_empty()).clicked();
    let who = picked.or_else(|| (add || enter).then(|| typed.trim().to_string()).filter(|w| !w.is_empty()));
    if let Some(p) = pane_mut(app, slot) {
        (p.level, p.share) = (level, share);
        p.typed = if who.is_some() { String::new() } else { typed };
    }
    if let Some(who) = who.filter(|_| !busy) {
        let access = LEVELS.get(level).map_or("view", |(a, _)| a);
        set(app, ctx, slot, &who, access, share);
    }
}

/// What the section shows, for `ui.inspect`.
pub fn inspect(app: &FigApp, slot: Slot) -> Value {
    match pane(app, slot) {
        Some(p) => json!({"server": p.server, "file": p.file, "access": p.access, "open": p.open, "typed": p.typed}),
        None => Value::Null,
    }
}
