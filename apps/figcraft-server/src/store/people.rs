//! People let into files by name (`people_access`): behind a sign-in proxy the server believes
//! (`trust_remote_user`), the operator lets a person (`user:<name>`) or a group (`group:<name>`)
//! into a file with edit, comment or view access. Each person's team list shows only the files they
//! are let into, and they join with the file's team link of their access (one per access, made the
//! first time someone asks). Share links still work as before.
//!
//! Whoever publishes a file there is let in with edit access and may let others in (`share`);
//! anyone who may share a file changes who is let in from the app. People in the `people_admins`
//! group may manage every file. The server remembers who it has seen signed in, for the app to
//! offer when letting someone in.
//!
//! ```text
//! <data>/files/<id>/people.json  who is let in and with what access: [{"who", "access", "share"}]
//! <data>/people-seen.json        who was seen signed in: [{"user", "name", "groups", "seen"}]
//! ```

use figcraft_collab::message::{AccessGrant, KnownPerson, MAX_TEAM, TeamFile};
use figcraft_collab_net::hub::Person;
use serde::{Deserialize, Serialize};

use super::{Access, AdminReply, Entry, LINKS, OpenFile, Store, now, write_json};

pub const PEOPLE: &str = "people.json";

/// Who was seen signed in, at the data directory's root.
pub const SEEN: &str = "people-seen.json";

/// Most people remembered as seen (the longest unseen are forgotten first).
const MAX_SEEN: usize = 2_000;

/// A person seen again within this long isn't written down again (seconds).
const SEEN_EVERY: u64 = 3_600;

/// Longest name after `user:` or `group:`, in characters.
const MAX_WHO: usize = 128;

/// Most people and groups let into one file.
pub const MAX_PEOPLE: usize = 500;

/// What a server without `people_access` answers about people.
pub const NO_PEOPLE: &str = "this server doesn't let people into files by name (its operator can turn it on with people_access)";

/// What asking for a file someone isn't let into answers (the same as for a file that isn't there,
/// so the answer doesn't tell which files exist).
pub const NOT_LET_IN: &str = "you aren't let into this file (ask its owner), or it was removed";

/// What asking to change who is let in, without being let to, answers.
pub const NOT_SHARER: &str = "only someone who may share this file can change who is let in";

/// A person or group let into a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub who: String,
    pub access: Access,
    /// They may let others in too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share: bool,
}

/// Someone a sign-in proxy named, as last seen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub user: String,
    pub name: String,
    #[serde(default)]
    pub groups: Vec<String>,
    /// Seconds since 1970, UTC.
    pub seen: u64,
}

/// Whether `grant` is for `person`: their user, or one of their groups.
fn names(grant: &Grant, person: &Person) -> bool {
    grant.who.strip_prefix("user:").is_some_and(|u| u == person.user)
        || grant.who.strip_prefix("group:").is_some_and(|name| person.groups.iter().any(|p| p == name))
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
    entry.people.iter().filter(|g| names(g, person)).map(|g| g.access).max_by_key(|a| rank(*a))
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

    /// Let `who` into `file` with `access`, or no longer (`None`); `share`: they may let others in.
    /// Lowering or taking away someone's access revokes the file's team links (the ids), so
    /// whoever is in it with one reconnects and is let in again by what they have now.
    pub(super) fn grant(&mut self, file: &str, who: &str, access: Option<Access>, share: bool) -> Result<Vec<String>, String> {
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
            entry.people.push(Grant { who: who.clone(), access, share });
        }
        if let Err(e) = write_json(&people_path, &entry.people) {
            entry.people = before;
            return Err(format!("couldn't keep who is let in: {e}"));
        }
        log::info!("event=people file={file} who={who} access={} share={share}", access.map_or("none", Access::id));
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

    /// Whether `person` may manage every file (they are in the `people_admins` group).
    pub(super) fn is_admin(&self, person: &Person) -> bool {
        let admins = &self.cfg.hosting.admins;
        self.cfg.hosting.people && !admins.is_empty() && person.groups.iter().any(|g| g == admins)
    }

    /// Whether `person` may change who is let into `file`.
    pub(super) fn may_share(&self, file: &str, person: &Person) -> bool {
        self.is_admin(person) || self.files.get(file).is_some_and(|e| e.people.iter().any(|g| g.share && names(g, person)))
    }

    /// Remember that `person` was seen signed in now (written down when they are new, their
    /// name or groups changed, or they weren't seen for a while).
    pub(super) fn saw(&mut self, person: &Person) {
        if !self.cfg.hosting.people {
            return;
        }
        let t = now();
        let fresh = Seen { user: person.user.clone(), name: person.name.clone(), groups: person.groups.clone(), seen: t };
        match self.seen.iter_mut().find(|s| s.user == person.user) {
            Some(s) if s.name == fresh.name && s.groups == fresh.groups && t.saturating_sub(s.seen) < SEEN_EVERY => return,
            Some(s) => *s = fresh,
            None => self.seen.push(fresh),
        }
        if self.seen.len() > MAX_SEEN {
            self.seen.sort_by_key(|s| std::cmp::Reverse(s.seen));
            self.seen.truncate(MAX_SEEN);
        }
        if let Err(e) = write_json(&self.root.join(SEEN), &self.seen) {
            log::warn!("event=people_seen_failed reason={e:?}");
        }
    }

    /// Who the sign-in proxy says `person` is.
    pub(super) fn whoami(&self, person: Option<&Person>) -> AdminReply {
        match person {
            Some(p) => AdminReply::You { user: p.user.clone(), name: p.name.clone(), groups: p.groups.clone(), admin: self.is_admin(p) },
            None => AdminReply::Failed { reason: "no sign-in proxy named you on this connection".into() },
        }
    }

    /// Who is let into `file`, for `person` (`None`: the server key), who must be let in or may
    /// manage it.
    pub(super) fn access_list(&self, file: &str, person: Option<&Person>) -> AdminReply {
        if !self.cfg.hosting.people {
            return AdminReply::Failed { reason: NO_PEOPLE.into() };
        }
        let Some(entry) = self.files.get(file) else { return AdminReply::Failed { reason: NOT_LET_IN.into() } };
        let share = person.is_none_or(|p| self.may_share(file, p));
        if !share && person.is_some_and(|p| access_of(entry, p).is_none()) {
            return AdminReply::Failed { reason: NOT_LET_IN.into() };
        }
        let name_of =
            |who: &str| who.strip_prefix("user:").and_then(|u| self.seen.iter().find(|s| s.user == u)).map(|s| s.name.clone()).unwrap_or_default();
        let grants =
            entry.people.iter().map(|g| AccessGrant { who: g.who.clone(), access: g.access, share: g.share, name: name_of(&g.who) }).collect();
        AdminReply::Access { share, grants }
    }

    /// [`grant`](Self::grant) for `person` (`None`: the server key), who must be let to share
    /// `file`.
    pub(super) fn set_access(
        &mut self,
        file: &str,
        who: &str,
        access: Option<Access>,
        share: bool,
        person: Option<&Person>,
    ) -> Result<Vec<String>, String> {
        if !self.cfg.hosting.people {
            return Err(NO_PEOPLE.into());
        }
        if !self.files.contains_key(file) {
            return Err(NOT_LET_IN.into());
        }
        if let Some(p) = person
            && !self.may_share(file, p)
        {
            return Err(if self.files.get(file).is_some_and(|e| access_of(e, p).is_some()) { NOT_SHARER } else { NOT_LET_IN }.into());
        }
        self.grant(file, who, access, share && access.is_some())
    }

    /// The people seen signed in (most recently seen first) and their groups (sorted).
    pub(super) fn people_seen(&self) -> AdminReply {
        if !self.cfg.hosting.people {
            return AdminReply::Failed { reason: NO_PEOPLE.into() };
        }
        let mut seen: Vec<&Seen> = self.seen.iter().collect();
        seen.sort_by(|a, b| b.seen.cmp(&a.seen).then_with(|| a.user.cmp(&b.user)));
        let people = seen.iter().map(|s| KnownPerson { user: s.user.clone(), name: s.name.clone(), seen: s.seen }).collect();
        let mut groups: Vec<String> = self.seen.iter().flat_map(|s| s.groups.iter().cloned()).collect();
        groups.sort();
        groups.dedup();
        AdminReply::Directory { people, groups }
    }
}
