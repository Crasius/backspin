//! The settings pages an app has open of a program that keeps copies: a view's thread each.

use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_ipc::ClientId;

use super::{Draw, OpenView};
use crate::copies::Shows;

type Make = Box<dyn Fn() -> Draw + Send + Sync>;

/// The open pages, by the app and its number (module doc).
pub struct Pages {
    make: Make,
    open: Mutex<HashMap<(ClientId, u32), OpenView>>,
}

impl Pages {
    /// `make` gives the draw of the page, one per open.
    pub fn new(make: impl Fn() -> Draw + Send + Sync + 'static) -> Self {
        Self { make: Box::new(make), open: Mutex::default() }
    }

    fn all(&self) -> MutexGuard<'_, HashMap<(ClientId, u32), OpenView>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shows for Pages {
    fn open(&self, by: (ClientId, u32), section: &str) -> io::Result<()> {
        let view = OpenView::open(section, format!("copy-view-{}", by.1), (self.make)())?;
        self.all().insert(by, view);
        Ok(())
    }

    fn close(&self, by: (ClientId, u32)) {
        let view = self.all().remove(&by);
        if let Some(view) = view {
            view.close();
        }
    }

    fn gone(&self, client: ClientId) {
        let left: Vec<_> = self.all().extract_if(|(of, _), _| *of == client).collect();
        for (_, view) in left {
            view.close();
        }
    }

    fn draw_again(&self) {
        self.all().values().for_each(OpenView::draw_again);
    }

    fn close_all(&self) {
        let open = std::mem::take(&mut *self.all());
        open.into_values().for_each(OpenView::close);
    }
}
