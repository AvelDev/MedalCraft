//! Friends, invitations, blocks and the switch of the status. The list is asked for when the
//! view opens and on request.
use super::{
    Form, Friend, Friends as View, Gui, MainWindow, Place, lang::tr, model, presence, text, with,
};
use medalcraft_core::community::{
    Community, CommunityError, CommunityResult, Person, Relation, RelationChange,
};
use medalcraft_engine::config as settings_io;
use presence::{Presence, Shown};
use slint::{ComponentHandle, SharedString};
use std::{future::Future, sync::Arc};

#[derive(Default)]
pub struct Friends {
    people: Vec<Person>,
    /// Another person signed in, so older answers do not count.
    visit: u32,
    presence: Option<Presence>,
}

fn row(p: &Person, fresh: bool) -> Friend {
    let (state, online, note) = match &p.relation {
        Relation::Friend { .. } if !fresh => ("friend", false, tr!("Status unknown").into()),
        Relation::Friend {
            online: true,
            game: Some(game),
        } => ("friend", true, tr!("Playing {game}", game = game)),
        Relation::Friend { online: true, .. } => ("friend", true, tr!("Online").into()),
        Relation::Friend { .. } => ("friend", false, tr!("Offline").into()),
        Relation::Received => ("received", false, tr!("Invites you to be friends").into()),
        Relation::Sent => ("sent", false, tr!("Waiting for an answer").into()),
        Relation::Blocked => ("blocked", false, tr!("Blocked person").into()),
    };
    let initial: String = p.nick.chars().take(1).collect();
    Friend {
        id: p.id.as_str().into(),
        nick: p.nick.as_str().into(),
        initial: initial.to_uppercase().into(),
        state: state.into(),
        online,
        note: note.into(),
    }
}

/// Order of the list: people online, then by nick.
fn sort(people: &mut [Person]) {
    people.sort_by_key(|p| {
        let first = match &p.relation {
            Relation::Friend { online, .. } => !online,
            relation => *relation != Relation::Received,
        };
        (first, p.nick.to_lowercase())
    });
}

/// In the order of the tabs.
fn on_tab(tab: i32, relation: &Relation) -> bool {
    match tab {
        0 => matches!(relation, Relation::Friend { .. }),
        1 => matches!(relation, Relation::Friend { online: true, .. }),
        2 => matches!(relation, Relation::Received | Relation::Sent),
        _ => *relation == Relation::Blocked,
    }
}

impl Gui {
    fn friends_view(&self) -> View<'_> {
        self.ui.global::<View>()
    }

    /// `fresh`: the list has just come, so it is known who is online.
    pub(super) fn show_people(&self, fresh: bool) {
        let view = self.friends_view();
        let people = &self.friends.people;
        let count = |tab| people.iter().filter(|p| on_tab(tab, &p.relation)).count() as i32;
        view.set_count_all(count(0));
        view.set_count_online(if fresh { count(1) } else { 0 });
        view.set_count_waiting(count(2));
        view.set_count_blocked(count(3));
        let tab = view.get_tab();
        let shown = people
            .iter()
            .filter(|p| on_tab(tab, &p.relation) && (fresh || tab != 1));
        view.set_people(model(shown.map(|p| row(p, fresh)).collect()));
        view.set_fresh(fresh);
    }

    pub(super) fn forget_friends(&mut self) {
        self.friends.visit += 1;
        self.friends.people.clear();
        self.friends.presence = None;
        self.show_people(true);
        let view = self.friends_view();
        view.set_state(self.friends_without_list().into());
        view.set_problem(SharedString::default());
        view.set_nick(SharedString::default());
        view.set_busy(false);
        view.set_sharing(false);
    }

    fn friends_without_list(&self) -> &'static str {
        if self.has_server() {
            "out"
        } else if self.settings.community.is_set() {
            "missing"
        } else {
            "off"
        }
    }

    fn ask_about_friends<T: Send + 'static, F>(
        &mut self,
        question: impl FnOnce(Arc<dyn Community>) -> F,
        then: impl FnOnce(&mut Gui, CommunityResult<T>) + Send + 'static,
    ) where
        F: Future<Output = CommunityResult<T>> + Send + 'static,
    {
        self.friends_view().set_busy(true);
        self.friends_view().set_problem(SharedString::default());
        let visit = self.friends.visit;
        self.ask_quietly(question, move |g, answer| {
            if g.friends.visit == visit {
                g.friends_view().set_busy(false);
                then(g, answer);
            }
        });
    }

    pub(super) fn load_friends(&mut self) {
        let view = self.friends_view();
        if !self.has_server() {
            view.set_state(self.friends_without_list().into());
            return;
        }
        if view.get_busy() {
            return;
        }
        if view.get_state() != "ready" {
            view.set_state("loading".into());
        }
        self.ask_about_friends(
            |c| async move {
                if c.signed_in()? {
                    c.people().await.map(Some)
                } else {
                    Ok(None)
                }
            },
            |g, answer| match answer {
                Ok(Some(people)) => {
                    g.friends.people = people;
                    sort(&mut g.friends.people);
                    g.show_people(true);
                    g.friends_view().set_state("ready".into());
                }
                Ok(None) => g.friends_view().set_state("out".into()),
                Err(e) => g.friends_problem(&e, true),
            },
        );
    }

    /// `loading`: there is no answer about who is online.
    fn friends_problem(&mut self, e: &CommunityError, loading: bool) {
        tracing::info!(error = %e, "friends");
        if e.is_gone() {
            self.account_problem(e);
        } else if matches!(e, CommunityError::Refused(code) if code == "no_profile") {
            self.friends_view().set_state("new".into());
            return;
        } else if self.friends_view().get_state() == "loading" {
            self.friends_view().set_state("problem".into());
        } else if loading {
            self.show_people(false);
        }
        let mut text = text::community(e);
        if self.friends_view().get_state() == "ready" && loading {
            text = format!("{text} {}", tr!("You see the last loaded list."));
        }
        self.friends_view().set_problem(text.into());
    }

    fn invite(&mut self) {
        let nick = self.friends_view().get_nick().trim().to_owned();
        if nick.is_empty() || self.friends_view().get_busy() {
            return;
        }
        self.ask_about_friends(
            |c| async move { c.invite(&nick).await },
            |g, answer| match answer {
                Ok(person) => {
                    let friend = matches!(person.relation, Relation::Friend { .. });
                    g.friends_view().set_nick(SharedString::default());
                    g.friends_view().set_tab(if friend { 0 } else { 2 });
                    let text = if friend {
                        tr!("You are friends now: {nick}.", nick = person.nick)
                    } else {
                        tr!("Invitation sent.").into()
                    };
                    g.put_person(&person.id.clone(), Some(person));
                    g.toast("ok", &text, None);
                }
                Err(e) => g.friends_problem(&e, false),
            },
        );
    }

    /// Replaces one person instead of asking for the whole list again.
    fn put_person(&mut self, id: &str, person: Option<Person>) {
        self.friends.people.retain(|p| p.id != id);
        self.friends.people.extend(person);
        sort(&mut self.friends.people);
        self.show_people(self.friends_view().get_fresh());
    }

    fn act_on_friend(&mut self, action: &str, id: &str) {
        let Some(person) = self.friends.people.iter().find(|p| p.id == id) else {
            return;
        };
        let nick = &person.nick;
        let change = match action {
            "accept" => RelationChange::Accept,
            "decline" => RelationChange::Decline,
            "cancel" => RelationChange::Cancel,
            "unblock" => RelationChange::Unblock,
            "remove" => {
                let text = tr!(
                    "{nick} will no longer see your status and you will not see theirs. You can invite each other again.",
                    nick = nick
                );
                self.dialog("remove-friend", vec![id.into()], "", &text);
                return;
            }
            "block" => {
                let friend = matches!(person.relation, Relation::Friend { .. });
                let text = if friend {
                    tr!(
                        "{nick} will not see your status or a new nickname, and invitations from this person will not reach you. You will no longer be friends. We do not tell this person about the block.",
                        nick = nick
                    )
                } else {
                    tr!(
                        "{nick} will not see your status or a new nickname, and invitations from this person will not reach you. We do not tell this person about the block.",
                        nick = nick
                    )
                };
                self.dialog("block", vec![id.into()], "", &text);
                return;
            }
            _ => return,
        };
        self.change_friend(change, id);
    }

    pub(super) fn change_friend(&mut self, change: RelationChange, id: &str) {
        if self.friends_view().get_busy() {
            return;
        }
        let id = id.to_owned();
        let asked = id.clone();
        self.ask_about_friends(
            |c| async move { c.change_relation(&asked, change).await },
            move |g, answer| match answer {
                Ok(person) => g.put_person(&id, person),
                Err(CommunityError::Refused(code)) if code == "gone" => {
                    g.load_friends();
                    g.toast(
                        "info",
                        tr!("This is out of date. Loading the list again."),
                        None,
                    );
                }
                Err(e) => g.friends_problem(&e, false),
            },
        );
    }

    // ---- status -----------------------------------------------------------------------

    /// After the start, a sign-in or a change of the switch.
    pub(super) fn follow_status(&mut self) {
        let wanted = self.settings.community.status && self.has_server();
        self.friends_view().set_sharing(wanted);
        if !wanted {
            self.friends.presence = None;
            return;
        }
        if self.friends.presence.is_none()
            && let Some(server) = self.server()
        {
            let visit = self.friends.visit;
            let ended = move |e: CommunityError| {
                super::post(move |g| {
                    if g.friends.visit == visit {
                        tracing::info!(error = %e, "the status is off");
                        if e.is_gone() {
                            g.account_problem(&e);
                        }
                        g.keep_status_switch(false);
                    }
                });
            };
            self.friends.presence = Some(Presence::start(&self.runtime, server, ended));
        }
        self.refresh_status();
    }

    /// Online is somebody who has the window open or plays. The name of the game goes no
    /// further than here without the switch.
    pub(super) fn refresh_status(&self) {
        if let Some(presence) = &self.friends.presence {
            let game = self.latest().game.clone();
            let shown = (!self.hidden || game.is_some()).then_some(Shown { game });
            presence.show(shown);
        }
    }

    /// Takes effect even when the file cannot be written.
    pub(super) fn keep_status_switch(&mut self, on: bool) -> bool {
        let mut saved = true;
        if self.settings.community.status != on {
            self.settings.community.status = on;
            if let Err(e) = settings_io::save(&self.config_path, &self.settings) {
                saved = false;
                let e = text::translate(&e.to_string());
                self.problem(&tr!("Settings not saved: {why}", why = e));
            }
        }
        self.follow_status();
        saved
    }

    fn toggle_status(&mut self) {
        let on = !self.settings.community.status;
        let presence = self.friends.presence.take();
        self.keep_status_switch(on);
        if let Some(presence) = presence {
            self.runtime.spawn(async move {
                if !presence.stop().await {
                    super::post(|g| {
                        let text = tr!("The status is off, but the server did not answer. The last one disappears from it within 15 minutes.");
                        g.toast("info", text, None);
                    });
                }
            });
        }
    }

    pub(super) fn take_presence(&mut self) -> Option<Presence> {
        self.friends.presence.take()
    }
}

pub fn connect(ui: &MainWindow) {
    let view = ui.global::<View>();
    view.on_refresh(|| with(Gui::load_friends));
    view.on_invite(|| with(Gui::invite));
    view.on_act(|action, id| with(|g| g.act_on_friend(&action, &id)));
    view.on_pick_tab(|tab| {
        with(|g| {
            g.friends_view().set_tab(tab);
            g.show_people(g.friends_view().get_fresh());
        });
    });
    view.on_toggle_sharing(|| with(Gui::toggle_status));
    view.on_set_up(|| {
        with(|g| {
            g.ui.global::<Form>().set_section("account".into());
            g.go(Place::new("settings", ""));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_online_and_invitations_come_first() {
        let person = |nick: &str, relation| Person {
            id: nick.into(),
            nick: nick.into(),
            relation,
        };
        let friend = |nick, online, game: Option<&str>| {
            let game = game.map(str::to_owned);
            person(nick, Relation::Friend { online, game })
        };
        let mut people = vec![
            person("a", Relation::Sent),
            friend("ż", true, Some("Game")),
            friend("B", false, None),
            person("z", Relation::Received),
            friend("a2", false, None),
            person("c", Relation::Blocked),
        ];
        sort(&mut people);
        let tab = |tab| -> Vec<&str> {
            let shown = people.iter().filter(|p| on_tab(tab, &p.relation));
            shown.map(|p| p.nick.as_str()).collect()
        };
        assert_eq!(tab(0), ["ż", "a2", "B"]);
        assert_eq!(tab(1), ["ż"]);
        assert_eq!(tab(2), ["z", "a"]);
        assert_eq!(tab(3), ["c"]);
        let player = people.iter().find(|p| p.nick == "ż").unwrap();
        assert_eq!(row(player, true).note, "Playing Game");
        assert!(!row(player, false).online);
    }
}
