//! What the app and the settings page ask of the control thread (`super`, module doc, The app's
//! messages): the contract's messages that reach the mailbox, the page's asks
//! (`crate::ui::Ask`), the connection test and the page's model.
//!
//! # An upload the user asks for
//! "Upload now" on a clip asks the plan for it (`super::due`). Picked on a multi-selection it
//! arrives once per selected clip, also for clips it does not fit
//! (`bsp_addon::message::action`, A selection). A clip whose video left this PC, or that is up
//! as its video is now, has nothing to send: its ask is dropped here, where a look at the
//! clip's own files tells ([`nothing_to_send`]), else at the plan's next read
//! (`super::due::Due::read`). Either way the job ends as done with nothing to say, and the
//! slots go out once more (`super::status::Board::owe_slots`), because the app shows a clip as
//! queued from its own ask until slots come.
//!
//! # Saving the target
//! The page's "Save and test" writes the keys the user typed to the Credential Manager, the
//! target into the add-on's settings file in place of the first, and applies both at once. The
//! test follows in the next round (below), also while a game runs.
//!
//! # The connection test
//! The module's gate stays closed for a target without a passing test
//! (`bsp_cloud::gate::WaitReason::NotTested`). While that is the only thing that holds the
//! uploads back, the control thread tests the target once on a thread of its own (`cloud-s3-check`); the result comes back as mail. A passing test
//! writes its time and the key's rights into the target entry and the settings file; a failing
//! one is shown on the page and is not tried again until the target entry changes.
//!
//! # Clips from the bucket
//! The page's "Add to library" reads the bucket on a thread of its own (`crate::restore`), one at a
//! time, at once also while a game runs or the uploads are paused. Another target ends it, and what
//! the page showed of it goes.

use std::sync::Arc;

use bsp_addon::message::status::{Activity, InFlight};
use bsp_addon::message::{self, FromAddon, ToAddon};
use bsp_cloud::files;
use bsp_cloud::target::{Probe, Target};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, kept, language, t, text};
use bsp_ipc::ClientId;
use bsp_model::ids::ClipId;
use bsp_model::time::utc_offset_minutes;
use bsp_store::json_file::LoadNote;
use bsp_store::library::read_entry;
use bsp_store::settings_file;

use super::Control;
use super::measure::MEASURING;
use crate::addon::{self, Asked};
use crate::mailbox::Mail;
use crate::restore::{self, Step};
use crate::ui::{Ask, Model, Restore, Speed, Test};

/// One of the contract's messages on the control thread (module doc).
pub(super) fn on_command(control: &mut Control, client: ClientId, command: &ToAddon) {
    match command {
        ToAddon::Hello { contracts, base_version, .. } => {
            tracing::info!("The app {base_version} says hello.");
            let welcome = bsp_addon_kit::program::welcome(&addon::manifest(), contracts);
            control.board.send(client, &welcome);
        }
        // The front took it over (`bsp_addon_kit::language`); the round after this message sends
        // the status and the slots in it.
        ToAddon::SetLanguage { .. } => {}
        ToAddon::QueryStatus => control.board.answer(client),
        ToAddon::Pause => pause(control, true),
        ToAddon::Resume => pause(control, false),
        ToAddon::Shutdown => {
            tracing::info!("Shutdown requested by {client}.");
            control.quit = true;
        }
        ToAddon::Invoke { job, action, clip, .. } => {
            let job = *job;
            let answer =
                match addon::asked(action, clip.as_deref()).and_then(|a| invoked(control, a)) {
                    Ok(()) => FromAddon::Done {
                        job,
                        outcome: message::Outcome::default(),
                        sentence: None,
                        copies: None,
                    },
                    Err(why) => FromAddon::Failed { job, sentence: why.said() },
                };
            control.board.send(client, &answer);
        }
        ToAddon::Watch { on } => control.board.watch(client, *on),
        other => control.board.fail(client, other.label(), addon::NOT_OFFERED),
    }
}

fn pause(control: &mut Control, paused: bool) {
    tracing::info!("{}", if paused { "Paused." } else { "Resumed." });
    control.paused = paused;
}

/// Runs one of the add-on's actions; why not, in the user's words.
fn invoked(control: &mut Control, asked: Asked) -> Result<(), Kept> {
    match asked {
        Asked::ReloadSettings => reload(control),
        Asked::UploadNow(clip) => {
            control.board.owe_slots();
            if nothing_to_send(control, clip) {
                tracing::info!("Upload now: clip {clip} has nothing to send.");
            } else {
                tracing::info!("Upload now: clip {clip}.");
                control.due.ask(clip);
            }
            Ok(())
        }
        Asked::UploadEdited(clip) => {
            tracing::info!("Upload now: clip {clip}, whose video the app finished writing.");
            control.board.owe_slots();
            control.due.ask_complete(clip);
            Ok(())
        }
        Asked::StopUpload(clip) => {
            tracing::info!("The user stops the upload of clip {clip}.");
            control.due.stop(clip);
            super::jobs::stop(control, super::jobs::Which::Clip(clip));
            Ok(())
        }
        Asked::MeasureLine => {
            tracing::info!("Measure again.");
            control.measuring.ask();
            Ok(())
        }
        // The front runs these on a thread of their own (`crate::front`).
        Asked::OnCopy(..) => Err(addon::NOT_OFFERED.into()),
    }
}

/// Whether "Upload now" on `clip` has nothing to send (module doc, An upload the user asks
/// for), by the clip's files as they are now: its video left this PC, or the target holds a
/// verified copy of the video as it is (the plan's rule, `bsp_cloud::plan`, The user's hand).
/// A clip the last library read did not find is the plan's to judge.
fn nothing_to_send(control: &Control, clip: ClipId) -> bool {
    let (Some(video), Some(live)) = (control.facts.video_path(clip), &control.live) else {
        return false;
    };
    match read_entry(&video) {
        Ok(entry) => CloudCopy::on(&entry.sidecar, &live.config.id)
            .is_some_and(|copy| copy.verified && copy.matches_video(entry.size, entry.modified)),
        Err(_) => !video.exists(),
    }
}

/// Reads the base's and the add-on's settings again; a file that cannot be read changes
/// nothing.
fn reload(control: &mut Control) -> Result<(), Kept> {
    let loaded = settings_file::load(&control.paths);
    let own = files::load_settings(&control.paths);
    let files = [
        (text!("reload.base"), &loaded.note), //
        (text!("reload.own"), &own.note),
    ];
    for (name, note) in files {
        match note {
            Some(LoadNote::Unreadable { error, .. }) => {
                return Err(kept!("reload.unreadable", name, error));
            }
            Some(note) => tracing::warn!("{}: {note:?}", name.source()),
            None => {}
        }
    }
    tracing::info!("Settings reloaded.");
    control.apply(&loaded.settings, own.settings);
    Ok(())
}

/// One ask of the settings page (module doc, Saving the target).
pub(super) fn on_view(control: &mut Control, ask: Ask) {
    match ask {
        Ask::Save { target, keys } => {
            tracing::info!("The settings page saves target {}.", target.id);
            if let Some(keys) = keys
                && let Err(error) = control.keys.store(&target.id, &keys)
            {
                let why = kept!("target.not_stored", error = error.to_string());
                control.test = Some(Test::Failed(why));
                return;
            }
            let mut cloud = control.cloud.clone();
            match cloud.targets.first_mut() {
                Some(first) => *first = *target,
                None => cloud.targets.push(*target),
            }
            if let Err(error) = files::save_settings(&control.paths, &cloud) {
                let why = kept!("target.not_saved", error = error.to_string());
                control.test = Some(Test::Failed(why));
                return;
            }
            let base = settings_file::load(&control.paths).settings;
            control.apply(&base, cloud);
            control.test = Some(Test::Waiting);
        }
        Ask::Test => {
            tracing::info!("The settings page asks for the connection test again.");
            control.tested = None;
            control.test = Some(Test::Waiting);
        }
        Ask::Rules(rules) => take_rules(control, *rules),
        Ask::Measure => {
            tracing::info!("The settings page asks to measure the line again.");
            control.measuring.ask();
        }
        Ask::Pause(paused) => pause(control, paused),
        Ask::AddClips => add_clips(control),
    }
}

/// Starts to bring the clips of the bucket into the library (module doc, Clips from the bucket).
fn add_clips(control: &mut Control) {
    let Some(live) = control.live.as_ref().filter(|_| control.restoring.is_none()) else { return };
    let target = match super::target::another(live, &control.keys) {
        Ok(target) => Arc::new(target),
        Err(why) => {
            control.restore = Some(Restore::Ended { added: 0, why: Some(why) });
            return;
        }
    };
    let stop = Arc::new(StopSignal::new());
    let connections = Arc::clone(&target);
    stop.on_stop(move || connections.hang_up());
    let (paths, config, now) =
        (control.paths.clone(), live.config.clone(), control.clock.wall_now());
    let (stopped, post) = (Arc::clone(&stop), control.post.clone());
    let spawned =
        std::thread::Builder::new().name("cloud-s3-restore".to_owned()).spawn(move || {
            let restore = restore::Restore {
                paths: &paths,
                config: &config,
                target: &target,
                stop: &stopped,
                now,
            };
            restore.run(&|step| post.send(Mail::Restore(step)));
        });
    match spawned {
        Ok(_detached) => {
            tracing::info!("The settings page asks for the clips in the bucket.");
            control.restoring = Some(stop);
            control.restore = Some(Restore::Reading);
        }
        Err(error) => tracing::error!("The bucket is not read: {error}"),
    }
}

/// One step of the clips from the bucket; the app hears of each batch that came.
pub(super) fn on_restore(control: &mut Control, step: Step) {
    let shown = match step {
        Step::Clips { done, total, added } => {
            if let Some(clip) = added {
                control.board.broadcast(&FromAddon::ClipChanged { clip: clip.to_string() });
            }
            Restore::Clips { done, total }
        }
        Step::Ended { added, why } => {
            let end = why.as_ref().map_or("the end".to_owned(), Kept::source);
            tracing::info!("{added} clips of the bucket joined the library, up to: {end}.");
            if control.restoring.take().is_some_and(|stop| stop.stopped()) {
                return;
            }
            Restore::Ended { added, why }
        }
    };
    if control.restoring.as_ref().is_none_or(|stop| !stop.stopped()) {
        control.restore = Some(shown);
    }
}

/// Another target: what still comes from the old one ends (module doc, Clips from the bucket).
pub(super) fn end_restore(control: &mut Control) {
    if let Some(stop) = &control.restoring {
        stop.stop();
    }
    control.restore = None;
}

/// The page's rules (`crate::ui::Ask::Rules`): the age, the kinds, the network limits and what
/// happens after an upload. The measurement and the targets' places stay the control thread's,
/// so a page that drew an older model cannot take a newer one back.
fn take_rules(control: &mut Control, rules: bsp_cloud::settings::CloudSettings) {
    let mut cloud = control.cloud.clone();
    cloud.upload_after = rules.upload_after;
    cloud.kinds = rules.kinds;
    cloud.playback = rules.playback;
    let measured = cloud.network.measured;
    cloud.network = rules.network;
    cloud.network.measured = measured;
    if let (Some(first), Some(asked)) = (cloud.targets.first_mut(), rules.targets.first())
        && first.id == asked.id
    {
        first.after_upload = asked.after_upload;
    }
    let cloud = cloud.normalized();
    if cloud == control.cloud {
        return;
    }
    tracing::info!("The settings page changes the rules.");
    if let Err(error) = files::save_settings(&control.paths, &cloud) {
        tracing::warn!("The rules were not saved: {error}");
        return;
    }
    let base = settings_file::load(&control.paths).settings;
    control.apply(&base, cloud);
}

/// Starts the connection test of the configured target when it has not run for this entry
/// (module doc).
pub(super) fn test_target(control: &mut Control) {
    let Some(live) = &control.live else { return };
    let Ok(target) = &live.s3 else { return };
    if control.tested.as_ref() == Some(&live.config) {
        return;
    }
    control.tested = Some(live.config.clone());
    control.test = Some(Test::Testing);
    let (target, id, post) = (Arc::clone(target), live.config.id.clone(), control.post.clone());
    let spawned = std::thread::Builder::new().name("cloud-s3-check".to_owned()).spawn(move || {
        if let Err(error) = bsp_addon_kit::threads::lower_thread_priority() {
            tracing::debug!("The connection test keeps normal priority: {error}");
        }
        let result = target.check().map_err(|error| error.what);
        post.send(Mail::Checked { target: id, result });
    });
    match spawned {
        Ok(_detached) => tracing::info!("Testing the connection to target {}.", live.config.id),
        Err(error) => tracing::error!("The connection test did not start: {error}"),
    }
}

/// The connection test of `id` ended (module doc).
pub(super) fn checked(control: &mut Control, id: &TargetId, result: Result<Probe, Kept>) {
    let probe = match result {
        Ok(probe) => probe,
        Err(why) => {
            tracing::warn!("The connection test of target {id} failed: {}", why.source());
            control.test = Some(Test::Failed(why));
            return;
        }
    };
    let check = probe.as_check(control.clock.wall_now());
    let Some(entry) = control.cloud.targets.iter_mut().find(|target| &target.id == id) else {
        return;
    };
    entry.last_check = Some(check);
    if let Some(live) = control.live.as_mut().filter(|live| &live.config.id == id) {
        live.config.last_check = Some(check);
        control.tested = Some(live.config.clone());
    }
    control.halted = None;
    let delete = if probe.can_delete { "may" } else { "may not" };
    tracing::info!("The connection test of target {id} passed; the key {delete} delete.");
    control.test = Some(Test::Passed { can_delete: probe.can_delete });
    control.revision += 1;
    if let Err(error) = files::save_settings(&control.paths, &control.cloud) {
        tracing::warn!("The connection test was not saved: {error}");
    }
}

/// Hands the settings page what it shows (`crate::ui::Model`); `flights` are the clips in
/// flight. Whether it shows another thing than before.
pub(super) fn show_page(control: &Control, flights: Vec<InFlight>) -> bool {
    let (now, offset) = (control.clock.now(), utc_offset_minutes());
    let job = control.running.iter().find(|running| running.measures && !running.stopping);
    let job = job.map(|running| (running.steps.now(), running.progress.sent()));
    let speed = Speed {
        local_now: control.clock.wall_now().with_offset_minutes(offset),
        offset_minutes: offset,
        ..control.measuring.shown(job, held(control), now)
    };
    let model = Model {
        cloud: control.cloud.clone(),
        keys_stored: control.live.as_ref().is_some_and(|live| live.keys_stored),
        status: control.board.shown().clone(),
        flights,
        paused: control.paused,
        test: control.test.clone(),
        restore: control.restore.clone(),
        speed,
        revision: control.revision,
    };
    let mut page = control.facts.page();
    let is_new = *page != model;
    *page = model;
    is_new
}

/// What holds an asked measurement back while none runs, in the user's words
/// (`crate::ui::speed`, While it runs): the job that runs first, or the status's reason.
fn held(control: &Control) -> Option<String> {
    match control.running.as_slice() {
        [] => {}
        [alone] if alone.alone() => {
            return Some(t!("speed.after_sweep").to_owned());
        }
        [_] => return Some(t!("speed.after_clip").to_owned()),
        _ => return Some(t!("speed.after_clips").to_owned()),
    }
    let why = match control.board.shown().activity {
        Activity::Paused => text!("speed.paused").get().to_owned(),
        Activity::Stopped => control.board.cause()?.said(),
        _ => control.waits_for.filter(|why| *why != MEASURING)?.get().to_owned(),
    };
    let mut chars = why.chars();
    let first = chars.next().filter(|_| !language().capital_nouns);
    let why = first.map_or(why.clone(), |first| first.to_lowercase().chain(chars).collect());
    Some(t!("speed.waits", why))
}
