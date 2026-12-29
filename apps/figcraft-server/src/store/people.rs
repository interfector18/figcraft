//! People let into files by name (`people_access`): behind a sign-in proxy the server believes
//! (`trust_remote_user`), the operator lets a person (`user:<name>`) or a group (`group:<name>`)
//! into a file with edit, comment or view access. Each person's team list shows only the files they
//! are let into, and they join with the file's team link of their access (one per access, made the
//! first time someone asks). Share links still work as before.
//!
//! ```text
//! <data>/files/<id>/people.json  who is let in and with what access: [{"who", "access"}]
//! ```

use figcraft_collab::message::{MAX_TEAM, TeamFile};
use figcraft_collab_net::hub::Person;
use serde::{Deserialize, Serialize};

use super::{Access, AdminReply, Entry, LINKS, OpenFile, Store, write_json};

pub const PEOPLE: &str = "people.json";

/// Longest name after `user:` or `group:`, in characters.
const MAX_WHO: usize = 128;

/// Most people and groups let into one file.
pub const MAX_PEOPLE: usize = 500;

/// What a server without `people_access` answers about people.
pub const NO_PEOPLE: &str = "this server doesn't let people into files by name (its operator can turn it on with people_access)";

/// What asking for a file someone isn't let into answers (the same as for a file that isn't there,
/// so the answer doesn't tell which files exist).
pub const NOT_LET_IN: &str = "you aren't let into this file (ask its owner), or it was removed";

/// A person or group let into a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub who: String,
    pub access: Access,
}

/// How much `access` lets someone do: edit over comment over view.
fn rank(access: Access) -> u8 {
    match access {
        Access::Edit => 2,
        Access::Comment => 1,
        Access::View => 0,
    }
}

/// `who` checked and tidied: `user:<name>` or `group:<name>`, a name of one line without commas.
pub fn parse_who(who: &str) -> Result<String, String> {
    let bad = || format!("`{who}` must be user:<name> or group:<name>");
    let (kind, name) = who.trim().split_once(':').ok_or_else(bad)?;
    let name = name.trim();
    if !matches!(kind, "user" | "group") || name.is_empty() || name.chars().count() > MAX_WHO || name.chars().any(|c| c.is_control() || c == ',') {
        return Err(bad());
    }
    Ok(format!("{kind}:{name}"))
}

/// The most `person` may do in `entry`: the best of their own grant and their groups'.
pub(super) fn access_of(entry: &Entry, person: &Person) -> Option<Access> {
    let user = format!("user:{}", person.user);
    entry
        .people
        .iter()
        .filter(|g| g.who == user || g.who.strip_prefix("group:").is_some_and(|name| person.groups.iter().any(|p| p == name)))
        .map(|g| g.access)
        .max_by_key(|a| rank(*a))
}

/// Whether someone with `has` may use a link of `access`.
pub(super) fn covers(has: Access, access: Access) -> bool {
    rank(has) >= rank(access)
}

impl Store {
    /// Who is let into `file` by name.
    pub(super) fn people(&mut self, file: &str) -> AdminReply {
        if !self.cfg.hosting.people {
            return AdminReply::Failed { reason: NO_PEOPLE.into() };
        }
        match self.entry(file) {
            Ok(e) => AdminReply::People(e.people.iter().map(|g| (g.who.clone(), g.access)).collect()),
            Err(reason) => AdminReply::Failed { reason },
        }
    }

    /// Let `who` into `file` with `access`, or no longer (`None`). Lowering or taking away
    /// someone's access revokes the file's team links (the ids), so whoever is in it with one
    /// reconnects and is let in again by what they have now.
    pub(super) fn grant(&mut self, file: &str, who: &str, access: Option<Access>) -> Result<Vec<String>, String> {
        if !self.cfg.hosting.people {
            return Err(NO_PEOPLE.into());
        }
        let who = parse_who(who)?;
        let (people_path, links_path) = (self.dir(file).join(PEOPLE), self.dir(file).join(LINKS));
        let entry = self.entry(file)?;
        let before = entry.people.clone();
        let old = before.iter().find(|g| g.who == who).map(|g| g.access);
        entry.people.retain(|g| g.who != who);
        if let Some(access) = access {
            if entry.people.len() >= MAX_PEOPLE {
                entry.people = before;
                return Err(format!("a file lets in at most {MAX_PEOPLE} people and groups by name: take one away first"));
            }
            entry.people.push(Grant { who: who.clone(), access });
        }
        if let Err(e) = write_json(&people_path, &entry.people) {
            entry.people = before;
            return Err(format!("couldn't keep who is let in: {e}"));
        }
        log::info!("event=people file={file} who={who} access={}", access.map_or("none", Access::id));
        let lowered = old.is_some_and(|old| access.is_none_or(|new| !covers(new, old)));
        if !lowered {
            return Ok(Vec::new());
        }
        let gone: Vec<String> = entry.links.iter().filter(|l| l.team.is_some()).map(|l| l.id.clone()).collect();
        let links = entry.links.clone();
        entry.links.retain(|l| l.team.is_none());
        if let Err(e) = write_json(&links_path, &entry.links) {
            entry.links = links;
            return Err(format!("{who} was let in with less, but the file's team links couldn't be revoked ({e}); try again"));
        }
        Ok(gone)
    }

    /// The files `person` is let into, most recently changed first (at most [`MAX_TEAM`]); none
    /// for someone the proxy didn't name.
    pub(super) fn team_of(&self, person: Option<&Person>, open: &dyn Fn(&str) -> Option<OpenFile>) -> AdminReply {
        let mut files: Vec<TeamFile> = person
            .map(|p| {
                self.files.iter().filter_map(|(id, e)| access_of(e, p).map(|access| TeamFile { file: self.info(id, e, open(id)), access })).collect()
            })
            .unwrap_or_default();
        files.sort_by(|a, b| b.file.updated.cmp(&a.file.updated).then_with(|| a.file.name.cmp(&b.file.name)));
        files.truncate(MAX_TEAM);
        AdminReply::Team { web: self.cfg.hosting.web.clone(), files }
    }

    /// The token of `file`'s team link for what `person` may do there.
    pub(super) fn team_link_of(&mut self, person: Option<&Person>, file: &str) -> Result<String, String> {
        let access = person.and_then(|p| self.files.get(file).and_then(|e| access_of(e, p))).ok_or(NOT_LET_IN)?;
        self.team_link_with(file, access).map(|l| l.token)
    }
}
