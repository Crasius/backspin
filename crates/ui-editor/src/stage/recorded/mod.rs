//! What the recorder stored of the user's mouse and keys beside the open clip, as the stage holds
//! it: the track's overview (`crate::input`) and its lane under the filmstrip ([`lane`]). A clip
//! without a companion `<stem>.bspinput` has none and shows no lane. What stands over the picture
//! is the add-ons' (`super::layers`).

pub(super) mod lane;

use bsp_model::ids::ClipId;

use super::Editor;
use crate::input::{self, Arrived, State};

/// The open clip's recorded input.
pub(super) struct Recorded {
    pub state: State,
    pub lane: lane::Drawn,
}

/// What the stage shows of the open clip's recorded input, for the walkthroughs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputShown {
    /// The track is read and its lane drawn from it.
    pub is_ready: bool,
    /// The strokes that hatch the typing guard's spans on the lane.
    pub hatches: usize,
}

impl Recorded {
    pub(super) fn shown(&self) -> InputShown {
        let is_ready = matches!(self.state, State::Ready(_));
        InputShown { is_ready, hatches: self.lane.hatches }
    }
}

/// Gives the session just opened its recorded input, where the clip has some.
pub(super) fn attach(editor: &mut Editor) {
    let Some(session) = editor.session.as_mut() else { return };
    let video = session.entry.video_path.as_path();
    if !input::has_track(video) {
        return;
    }
    let jobs = (&editor.env.spawner, &editor.done);
    input::open(session.entry.id, video, session.entry.sidecar.duration, jobs);
    session.recorded = Some(Recorded { state: State::Loading, lane: lane::Drawn::default() });
}

/// Takes what a job read of the track of clip `id`.
pub(super) fn arrived(editor: &mut Editor, id: ClipId, arrived: Arrived) {
    let session = editor.session.as_mut().filter(|session| session.entry.id == id);
    if let Some(recorded) = session.and_then(|session| session.recorded.as_mut()) {
        recorded.state = arrived.into();
    }
}
