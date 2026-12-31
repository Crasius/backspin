//! The app's side of the talk: it hands the add-on what happened and does what that asks for.

use std::collections::{BTreeSet, VecDeque};

use backspin_contract::clip::{Clip, Span};
use backspin_contract::message::{Changed, FromAddon, Level, Ticket, ToAddon};
use backspin_contract::op::{ClipOp, Fault, FaultKind, Media, MediaOp, Offer, RecorderOp, SignIn};
use backspin_contract::package::Permission;
use backspin_contract::place::Content;
use backspin_contract::storage::{Published, StorageOp};
use backspin_contract::{Blob, answer, decode, limits};

use super::{FOREIGN, Op, TestApp, missing, put};
use crate::Addon;
use crate::run;

impl<T: Addon> TestApp<T> {
    pub(super) fn tell(&mut self, message: ToAddon) {
        self.tell_all(VecDeque::from([message]));
    }

    pub(super) fn tell_all(&mut self, mut next: VecDeque<ToAddon>) {
        while let Some(message) = next.pop_front() {
            if let ToAddon::Changed(Changed::Clips(_)) = &message {
                self.seen = self.library.world.changes.get();
                self.fresh_subjects(&mut next);
            }
            let entered = run::enter(&self.runtime);
            let answers = run::handle(message);
            drop(entered);
            for answer in answers {
                self.take(answer, &mut next);
            }
        }
    }

    pub(super) fn take(&mut self, answer: FromAddon, next: &mut VecDeque<ToAddon>) {
        match answer {
            // Looks as before.
            FromAddon::Shown { view, revision, content } if content.0.is_empty() => {
                if let Some((own, _)) = self.shown.get_mut(&view) {
                    *own = revision;
                }
            }
            FromAddon::Shown { view, revision, content } => match decode(&content.0) {
                Ok(content) => {
                    if let Err(why) = limits::content(&content) {
                        let text = format!("the app does not show this: {why}");
                        self.logged.push((Level::Error, text));
                    }
                    if let Content::View(node) = &content {
                        self.eyes.entry(view).or_default().look_at(node);
                    }
                    self.shown.insert(view, (revision, content));
                }
                Err(error) => self.logged.push((Level::Error, error.to_string())),
            },
            FromAddon::Do { ticket, op } => self.work(ticket, op, next),
            FromAddon::Cancel(ticket) => {
                self.open.retain(|(own, _)| *own != ticket);
                self.asleep.retain(|(_, own)| *own != ticket);
            }
            FromAddon::Publish { topic, data } => self.published.push((topic, data)),
            FromAddon::Failed { text, detail, .. } => {
                self.failed.push(text);
                self.details.push(detail);
            }
            FromAddon::Log { level, text } => self.logged.push((level, text)),
            FromAddon::Returned { call, result } if call & FOREIGN != 0 => {
                self.returned.push((call, result));
            }
            // A call of its own has the number of the ticket that made it.
            FromAddon::Returned { call, result } => {
                next.push_back(ToAddon::Done { ticket: Ticket(call), result });
            }
            FromAddon::Setup { .. } => {}
        }
    }

    /// Asks what the app asks before it does this. Clips, and whatever an add-on says that heard or
    /// saw the user, go to a new place only after a yes, which holds until the address or a secret in
    /// it changes.
    fn ask_user(&mut self, op: &Op) -> Result<(), Fault> {
        let is_told = op.needs(self.library.knows_user.get()).contains(&Permission::SendClips);
        let bare = |page: &str| page.split(['?', '#']).next().unwrap_or_default().to_owned();
        let goes = match op {
            Op::Http(request) => Some((self.library.destination(request), request.url.as_str())),
            Op::SignIn(own) => Some((bare(&own.page), own.page.as_str())),
            _ => op.opens_address().map(|page| (bare(page), page)),
        };
        if let Some((place, to)) = goes.filter(|_| is_told) {
            if !self.destinations.contains(&place) {
                self.questions.push(format!("May clips go to {to}?"));
                match self.users_word() {
                    Ok(()) => _ = self.destinations.insert(place),
                    // The app says its words, without the button.
                    Err(_) if matches!(op, Op::Tell { .. }) => {}
                    Err(no) => return Err(no),
                }
            }
            return Ok(());
        }
        match op {
            Op::Confirm { title, .. } => {
                self.questions.push(title.clone());
                self.users_word()
            }
            Op::SignIn(_) | Op::AskSecret { .. } => self.users_word(),
            _ => Ok(()),
        }
    }

    fn users_word(&self) -> Result<(), Fault> {
        if self.says_no {
            let text = "The user said no".to_owned();
            return Err(Fault { kind: FaultKind::Declined, text });
        }
        Ok(())
    }

    fn work(&mut self, ticket: Ticket, op: Op, next: &mut VecDeque<ToAddon>) {
        self.did.push(op.clone());
        if self.held_up.iter().any(|own| own(&op)) {
            self.on_the_way.insert(ticket);
            return self.open.push((ticket, op));
        }
        self.answer(ticket, op, next);
    }

    pub(super) fn answer(&mut self, ticket: Ticket, op: Op, next: &mut VecDeque<ToAddon>) {
        if let Some(fault) = self.fault(&op).or_else(|| self.ask_user(&op).err()) {
            return next.push_back(ToAddon::Done { ticket, result: Err(fault) });
        }
        let mut progress = |data: Blob| next.push_back(ToAddon::Progress { ticket, data });
        let result = match &op {
            Op::Job { .. } | Op::Sheet { .. } => return self.open.push((ticket, op)),
            Op::Offer { .. } => {
                let url = "http://192.168.0.2:8080/clip".to_owned();
                progress(answer::OFFER.write(&Offer { url }));
                return self.open.push((ticket, op));
            }
            Op::Recorder(RecorderOp::Record { .. }) => {
                progress(answer::RECORDS.write(&true));
                return self.open.push((ticket, op));
            }
            Op::Sleep(span) => {
                self.asleep.push((self.library.world.now.get() + *span, ticket));
                return self.open.push((ticket, op));
            }
            Op::Point { point, about, .. } => {
                let given = self.gifts.get(&(point.clone(), about.0.clone()));
                progress(answer::GIFTS.write(&given.cloned().unwrap_or_default()));
                return self.open.push((ticket, op));
            }
            Op::Http(_) => {
                self.replies.pop_front().map(|own| answer::REPLY.write(&own)).ok_or_else(|| {
                    let text = "The test has no answer for this request".to_owned();
                    Fault { kind: FaultKind::Unreachable, text }
                })
            }
            Op::PickFolder { .. } => {
                Ok(answer::FOLDER.write(&self.picked_folder.clone().filter(|_| !self.says_no)))
            }
            Op::Media(op) => Ok(self.media(op)),
            // What lies there has the clip's own number; no clip here is one of another PC.
            Op::Storage(StorageOp::Publish { clip, .. }) => {
                Ok(answer::PUBLISHED.write(&Published {
                    video: format!("video-{}", clip.0),
                    length: self.clip_now(*clip).length,
                    ..Published::default()
                }))
            }
            Op::Storage(StorageOp::ClipsOf(_)) => Ok(answer::CLIPS_OF.write(&Vec::new())),
            Op::Storage(StorageOp::BringBack | StorageOp::OnlyThere) => Ok(answer::COUNT.write(&0)),
            Op::ReadFile { root, path } => {
                let files = self.library.files.borrow();
                let file = files.get(&(root.clone(), path.clone()));
                let file = file.map(|bytes| answer::FILE.write(&Blob(bytes.clone())));
                file.ok_or_else(|| missing(path))
            }
            Op::ListFiles { root, path } => {
                let files = self.library.files.borrow();
                let below = format!("{}/", path.trim_end_matches('/'));
                let names = files.keys().filter(|(own, _)| own == root).filter_map(|(_, file)| {
                    let name =
                        if path.is_empty() { Some(&**file) } else { file.strip_prefix(&below) };
                    name?.split('/').next()
                });
                let names: BTreeSet<_> = names.map(str::to_owned).collect();
                Ok(answer::NAMES.write(&names.into_iter().collect()))
            }
            Op::Call { interface, method, args, shape } => {
                if !self.setup.provides.contains(interface) {
                    // It waits for the two to meet.
                    if self.library.world.provided.borrow().contains(interface) {
                        return self.open.push((ticket, op));
                    }
                    let result = Err(missing(interface));
                    return next.push_back(ToAddon::Done { ticket, result });
                }
                return next.push_back(ToAddon::Call {
                    call: ticket.0,
                    interface: interface.clone(),
                    method: method.clone(),
                    args: args.clone(),
                    shape: *shape,
                });
            }
            _ => Ok(self.change(&op, next)),
        };
        next.push_back(ToAddon::Done { ticket, result });
    }

    fn media(&self, op: &MediaOp) -> Blob {
        let library = &self.library;
        match op {
            MediaOp::Compose(own) => {
                let length = own.parts.iter().map(|part| part.to - part.from).sum::<Span>();
                let length = own.cover.as_ref().map_or(length, |cover| length + cover.length);
                let (title, game) = (own.title.clone(), own.game.clone());
                answer::CLIP.write(&library.world.make(Clip {
                    title,
                    game,
                    length,
                    ..Clip::default()
                }))
            }
            MediaOp::Portable { .. } => {
                answer::MEDIA.write(&Media::Temp("portable.mp4".to_owned()))
            }
            MediaOp::ReadSound { clip, track, from, count } => {
                answer::SOUND.write(&library.sound(*clip, *track, *from, *count))
            }
            MediaOp::WriteSound { from, samples, .. } => {
                library.write_sound(*from, samples);
                answer::nothing()
            }
            MediaOp::CopyWithSound { clip, track, title } => {
                let id = library.world.make(Clip { title: title.clone(), ..self.clip_now(*clip) });
                library.sounds.borrow_mut().push((id, *track, library.written.take()));
                answer::CLIP.write(&id)
            }
            MediaOp::Draw { .. } | MediaOp::GiveBack { .. } => answer::nothing(),
        }
    }

    /// Why the app would not do it: the test said so, or `setup` asks for no permission.
    fn fault(&self, op: &Op) -> Option<Fault> {
        if let Some((_, fault)) = self.refused.iter().find(|(which, _)| which(op)) {
            return Some(fault.clone());
        }
        let not_allowed = |text| Some(Fault { kind: FaultKind::NotAllowed, text });
        if let Some(key) = self.changes_entered(op) {
            return not_allowed(format!("`{key}` is an address only the user enters"));
        }
        let wishes = &self.setup.permissions;
        let may = |asked: &Permission| wishes.iter().any(|wish| wish.permission.covers(asked));
        let knows_user = &self.library.knows_user;
        let needs = op.needs(knows_user.get());
        if let Some(lacks) = needs.iter().find(|own| !may(own)) {
            return not_allowed(lacks.missing());
        }
        knows_user.set(knows_user.get() || needs.iter().any(Permission::tells_of_user));
        match op {
            Op::Http(request) => self.library.may_reach(request).err(),
            _ => None,
        }
    }

    /// The address of the user's own that `op` would change.
    fn changes_entered(&self, op: &Op) -> Option<String> {
        let settings = self.library.settings.borrow();
        let now = match op {
            Op::SaveSettings { game: Some(game), .. } => settings.get(&Some(game.clone())),
            _ => None,
        };
        let now = now.or_else(|| settings.get(&None));
        self.setup.changes_entered(op, now).map(str::to_owned)
    }

    /// Does what only changes the test's own library.
    #[track_caller]
    fn change(&mut self, op: &Op, next: &mut VecDeque<ToAddon>) -> Blob {
        let library = &self.library;
        match op {
            Op::Save { name, value } => {
                let mut saved = library.saved.borrow_mut();
                put(&mut saved, name, value);
            }
            Op::SaveSettings { game, value } => {
                if game.is_none() {
                    library.note_texts(value, false);
                }
                library.settings.borrow_mut().insert(game.clone(), value.clone());
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::AskSecret { name } => {
                library.give_secret(name, None);
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::SignIn(SignIn { secret, .. }) => {
                library.give_secret(secret, Some("the token of the hour"));
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::SignOut { secret: name } | Op::ForgetSecret { name } => {
                library.secrets.borrow_mut().remove(name);
                library.entered.borrow_mut().remove(name);
                next.push_back(ToAddon::Changed(Changed::Settings));
            }
            Op::Clips(op) => {
                let changed = match op {
                    ClipOp::Tag { clips, add, remove } => {
                        library.change(clips, |clip| {
                            clip.tags.retain(|tag| !remove.contains(tag) && !add.contains(tag));
                            clip.tags.extend(add.iter().cloned());
                        });
                        clips.clone()
                    }
                    ClipOp::SetTitle { clip, title } => {
                        library.change(&[*clip], |clip| title.clone_into(&mut clip.title));
                        vec![*clip]
                    }
                    ClipOp::SetFavourite { clips, is_on } => {
                        library.change(clips, |clip| clip.favourite = *is_on);
                        clips.clone()
                    }
                    ClipOp::SetFacts { name, values } => {
                        let key = format!("{}/{name}", self.id);
                        for (clip, value) in values {
                            library.change(&[*clip], |clip| put(&mut clip.facts, &key, value));
                        }
                        values.iter().map(|(clip, _)| *clip).collect()
                    }
                    ClipOp::Delete(clips) => {
                        library.world.clips.borrow_mut().retain(|clip| !clips.contains(&clip.id));
                        library.world.changed();
                        clips.clone()
                    }
                    ClipOp::SetPicture { clip, .. } => vec![*clip],
                };
                next.push_back(ToAddon::Changed(Changed::Clips(changed)));
            }
            Op::Recorder(RecorderOp::Now { name, value }) => {
                let key = format!("{}/{name}", self.id);
                let mut said = library.said.borrow_mut();
                put(&mut said, &key, value);
            }
            Op::CloseSheet { id } => {
                let is_it = |own: &Op| matches!(own, Op::Sheet { id: own, .. } if own == id);
                if let Some(at) = self.open.iter().position(|(_, op)| is_it(op)) {
                    let (ticket, _) = self.open.remove(at);
                    next.push_back(ToAddon::Done { ticket, result: Ok(Blob::default()) });
                }
            }
            _ => {}
        }
        answer::nothing()
    }
}
