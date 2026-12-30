//! An add-on at work: its struct, what its `setup` said, and the way from a message to a method.

use std::any::Any;
use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::package;
use backspin_contract::place::{Content, Contribution, Does, Place, Stands, Subject};
use backspin_contract::view::Node;

use crate::Addon;
use crate::action::{Handler, Task};
use crate::interface::Asked;
use crate::run::{self, Calling, Draw, Host, Program};
use crate::setup::Setup;

struct Runs<T> {
    this: Rc<T>,
    setup: Setup<T>,
}

/// Starts the add-on `T` in the current runtime.
pub(crate) fn begin<T: Addon>(id: &str, host: Host) {
    run::begin(id, host);
    let setup = set_up();
    let this = Rc::new(T::default());
    run::keep_instance(Rc::clone(&this));
    let program: Rc<dyn Program> = Rc::new(Runs { this: Rc::clone(&this), setup });
    run::work_for(Rc::clone(&program));
    this.started();
    run::tell_own(&program, crate::event::Started);
}

/// What the add-on `T` adds, without an instance of it.
pub(crate) fn setup_of<T: Addon>() -> package::Setup {
    said(&set_up::<T>())
}

fn set_up<T: Addon>() -> Setup<T> {
    let mut setup = Setup::new();
    T::setup(&mut setup);
    setup.name_by_game();
    setup
}

fn said<T>(setup: &Setup<T>) -> package::Setup {
    let contributions = setup.added.iter().map(|added| added.contribution.clone()).collect();
    package::Setup { contributions, ..setup.says.clone() }
}

impl<T: Addon> Program for Runs<T> {
    fn setup(&self) -> package::Setup {
        said(&self.setup)
    }

    fn owner(&self) -> Rc<dyn Any> {
        Rc::clone(&self.this) as Rc<dyn Any>
    }

    fn method(&self, contribution: &str) -> Option<String> {
        let added = self.setup.added.iter().find(|added| added.contribution.id == contribution)?;
        Some(added.method.clone())
    }

    fn area(&self, contribution: &str) -> Option<(String, Stands)> {
        let mut added = self.setup.added.iter().map(|added| &added.contribution);
        let own = added.find(|own| own.id == contribution)?;
        match &own.place {
            Place::Region(name) if own.stands != Stands::Beside => Some((name.clone(), own.stands)),
            _ => None,
        }
    }

    fn gives_to(&self, contribution: &str) -> Option<String> {
        let mut added = self.setup.added.iter().map(|added| &added.contribution);
        match &added.find(|own| own.id == contribution)?.place {
            Place::Point(point) => Some(point.name.clone()),
            _ => None,
        }
    }

    fn opens(&self, region: &str) -> bool {
        self.setup.says.regions.iter().any(|own| own == region)
    }

    fn draw(&self, contribution: &str) -> Option<Draw> {
        let added = self.setup.added.iter().find(|added| added.contribution.id == contribution)?;
        let (this, drawn) = (Rc::clone(&self.this), Rc::clone(added.drawn.as_ref()?));
        let stands = added.stands.clone();
        // The page the user is on goes with its line in the navigation or the settings, not before it.
        let is_page = matches!(added.contribution.place, Place::Page | Place::Settings);
        Some(Rc::new(move |subject, handlers| {
            let asked = if let Subject::Whether(about) = subject { Some(&**about) } else { None };
            let is_there =
                || stands.as_ref().is_none_or(|own| own(&this, asked.unwrap_or(subject)));
            match asked {
                None if is_page => drawn(&this, subject, handlers),
                _ if !is_there() => Content::Nothing,
                None => drawn(&this, subject, handlers),
                Some(_) => Content::View(Node::default()),
            }
        }))
    }

    fn is_menu(&self, contribution: &str) -> bool {
        let is_it = |own: &Contribution| {
            own.id == contribution && own.place == Place::ClipMenu && own.does == Does::Asks
        };
        self.setup.added.iter().any(|added| is_it(&added.contribution))
    }

    fn closes(&self, contribution: &str) -> Option<Handler> {
        let added = self.setup.added.iter().find(|added| added.contribution.id == contribution)?;
        added.closes.clone()
    }

    fn run(&self, contribution: &str, subject: Subject) -> Option<Task> {
        let added = self.setup.added.iter().find(|added| added.contribution.id == contribution)?;
        added.runs.as_ref()?(Rc::clone(&self.this), subject)
    }

    fn event(&self, topic: &str, data: &Blob) -> Vec<Task> {
        let heard = self.setup.heard.iter().filter(|(own, _)| *own == topic);
        heard.filter_map(|(_, heard)| heard(Rc::clone(&self.this), data)).collect()
    }

    fn call(&self, asked: Asked) -> Option<Calling> {
        let (_, served) = self.setup.served.iter().find(|(own, _)| *own == asked.interface)?;
        served(Rc::clone(&self.this), asked)
    }
}
