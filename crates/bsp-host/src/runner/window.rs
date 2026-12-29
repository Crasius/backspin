//! What views show, on its way to the windows ([`Windows`]).
//!
//! It goes straight into the window's pipe while there is room. A window that does not read holds
//! nobody up: what a view shows then waits here, only the newest of each view, and one thread
//! hands it on as the window reads, until nothing waits any more. So a window that hangs costs at
//! most one content per open view, and the add-on goes on, with a game's questions above all.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use backspin_contract::Blob;
use backspin_contract::link::FromHost;
use backspin_contract::message::ViewId;
use bsp_ipc::{ClientId, HostPipe, PipeSender};

/// Answers of one view that say only "as before"; a window that missed the chain asks anew.
const MOST_SAME: usize = 32;

/// The host's views, and what waits for each window.
pub(crate) struct Windows {
    pub(crate) app: PipeSender<HostPipe>,
    /// Whose a view is, and the window's own number for it.
    views: Mutex<HashMap<ViewId, (ClientId, ViewId)>>,
    waiting: Mutex<HashMap<ClientId, Waiting>>,
}

/// What waits for one window, in the order the views got something new. It is there exactly while
/// a thread hands it on.
#[derive(Default)]
struct Waiting {
    order: VecDeque<ViewId>,
    news: HashMap<ViewId, News>,
}

/// What a window has not heard of one of its views.
#[derive(Default)]
struct News {
    shown: Vec<(u64, Blob)>,
    /// The add-on is done with what the user did in it.
    is_done: bool,
}

impl Waiting {
    fn of(&mut self, view: ViewId) -> &mut News {
        self.news.entry(view).or_insert_with(|| {
            self.order.push_back(view);
            News::default()
        })
    }

    fn put(&mut self, view: ViewId, revision: u64, content: Blob) {
        let own = &mut self.of(view).shown;
        match own.last_mut() {
            // The whole content waits, and what is new is only what a click on it means.
            Some((last, whole)) if content.0.is_empty() && !whole.0.is_empty() => *last = revision,
            _ => {
                if !content.0.is_empty() || own.len() >= MOST_SAME {
                    own.clear();
                }
                own.push((revision, content));
            }
        }
    }

    fn take(&mut self) -> Option<(ViewId, News)> {
        loop {
            let view = self.order.pop_front()?;
            if let Some(own) = self.news.remove(&view) {
                return Some((view, own));
            }
        }
    }
}

impl Windows {
    pub(crate) fn new(app: PipeSender<HostPipe>) -> Self {
        Self { app, views: Mutex::default(), waiting: Mutex::default() }
    }

    fn views(&self) -> MutexGuard<'_, HashMap<ViewId, (ClientId, ViewId)>> {
        self.views.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn waiting(&self) -> MutexGuard<'_, HashMap<ClientId, Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `view` is the window's `own` from now on.
    pub(crate) fn open(&self, view: ViewId, client: ClientId, own: ViewId) {
        self.views().insert(view, (client, own));
    }

    pub(crate) fn close(&self, view: ViewId) {
        let Some((client, _)) = self.views().remove(&view) else { return };
        self.forget(client, view);
    }

    /// What a start of an add-on that is over showed in `view` and nobody has seen yet goes.
    pub(crate) fn forget(&self, client: ClientId, view: ViewId) {
        if let Some(waiting) = self.waiting().get_mut(&client) {
            waiting.news.remove(&view);
            waiting.order.retain(|own| *own != view);
        }
    }

    /// The window's own number of a view.
    pub(crate) fn own(&self, view: ViewId) -> Option<ViewId> {
        self.views().get(&view).map(|(_, own)| *own)
    }

    /// Hands on what a view shows. It never waits for the window.
    pub(crate) fn show(self: &Arc<Self>, view: ViewId, revision: u64, content: Blob) {
        self.tell(view, News { shown: vec![(revision, content)], is_done: false });
    }

    /// The add-on is done with something the user did in a view ([`FromHost::Done`]).
    pub(crate) fn done(self: &Arc<Self>, view: ViewId) {
        self.tell(view, News { shown: Vec::new(), is_done: true });
    }

    fn tell(self: &Arc<Self>, view: ViewId, news: News) {
        let Some((client, own)) = self.views().get(&view).copied() else { return };
        // Held over the sending, so nothing newer of the view passes this.
        let mut waiting = self.waiting();
        if !waiting.contains_key(&client) && self.app.has_room(client) {
            return self.send(client, own, news);
        }
        let is_first = !waiting.contains_key(&client);
        let behind = waiting.entry(client).or_default();
        behind.of(view).is_done |= news.is_done;
        for (revision, content) in news.shown {
            behind.put(view, revision, content);
        }
        if !is_first {
            return;
        }
        drop(waiting);
        let windows = Arc::clone(self);
        let started = thread::Builder::new()
            .name("bsp-host-window".into())
            .spawn(move || windows.hand_on(client));
        if let Err(error) = started {
            tracing::error!("no thread for a window that is behind: {error}");
            self.waiting().remove(&client);
        }
    }

    /// Gives a window what waits for it as it reads, until nothing does.
    fn hand_on(&self, client: ClientId) {
        loop {
            self.app.await_room(client);
            let mut waiting = self.waiting();
            let Some((view, news)) = waiting.get_mut(&client).and_then(Waiting::take) else {
                waiting.remove(&client);
                return;
            };
            let Some(own) = self.own(view) else { continue };
            self.send(client, own, news);
        }
    }

    fn send(&self, client: ClientId, view: ViewId, News { shown, is_done }: News) {
        let shown = shown.into_iter().map(|(revision, content)| FromHost::Shown {
            view,
            revision,
            content,
        });
        for message in shown.chain(is_done.then_some(FromHost::Done(view))) {
            if let Err(error) = self.app.send(client, &message) {
                tracing::debug!("a view had nobody to go to: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(waiting: &mut Waiting) -> Vec<(u64, u64, usize)> {
        let mut all = Vec::new();
        while let Some((view, news)) = waiting.take() {
            all.extend(news.shown.iter().map(|(revision, own)| (view.0, *revision, own.0.len())));
        }
        all
    }

    #[test]
    fn only_the_newest_of_a_view_waits_and_what_a_click_means_goes_with_it() {
        let mut own = Waiting::default();
        own.put(ViewId(1), 1, Blob(vec![0; 10]));
        own.put(ViewId(2), 1, Blob(vec![0; 5]));
        own.put(ViewId(1), 2, Blob(vec![0; 20]));
        own.put(ViewId(1), 3, Blob::default());
        assert_eq!(all(&mut own), [(1, 3, 20), (2, 1, 5)]);
    }

    #[test]
    fn a_chain_of_the_same_goes_whole_until_it_is_too_long() {
        let mut own = Waiting::default();
        own.put(ViewId(1), 7, Blob::default());
        own.put(ViewId(1), 8, Blob::default());
        assert_eq!(all(&mut own), [(1, 7, 0), (1, 8, 0)]);
        for revision in 9..9 + 10 * MOST_SAME as u64 {
            own.put(ViewId(1), revision, Blob::default());
        }
        assert!(all(&mut own).len() <= MOST_SAME);
    }
}
