//! A view on its way to the app: its components are drawn, its handlers get their numbers.
//!
//! What whoever uses a component says of it (`NoteRow::new(note).tip(..)`) and what the component drew are
//! one view before either is sent ([`Inside::take_on`]). So a word means there what it means anywhere: of
//! two tips the later one opens and nothing of the other begins, of two clicks both are heard.

use std::collections::BTreeMap;

use backspin_contract::drawing::Shape;
use backspin_contract::view::{Kind, Look, Node, On, Reaction};

use super::alive::{self, Parts};
use super::{Inside, View};
use crate::action::{Handler, Listed, both};
use crate::run::{self, Described, Standing};
use crate::view::entries;

/// What is collected while a view is sent.
struct Sending<'a> {
    handlers: &'a mut Vec<Handler>,
    /// What says the clips of its lines, by the key of [`View::shows`], where the lines are asked for
    /// one by one.
    lists: Option<BTreeMap<String, Listed>>,
    /// The user gets to see it, so what its components do begins.
    is_shown: bool,
}

#[expect(clippy::multiple_inherent_impl, reason = "how a view is sent stands in a file of its own")]
impl View {
    /// The tree as the app gets it, its handlers put into the list.
    pub(crate) fn into_node(self, handlers: &mut Vec<Handler>) -> Node {
        *self.sent(&mut Sending { handlers, lists: None, is_shown: true })
    }

    /// The same, and apart from it what says the clips of its lines, by their keys.
    pub(crate) fn into_node_with_lists(
        self,
        handlers: &mut Vec<Handler>,
    ) -> (Node, BTreeMap<String, Listed>) {
        let mut to = Sending { handlers, lists: Some(BTreeMap::new()), is_shown: true };
        let node = *self.sent(&mut to);
        (node, to.lists.unwrap_or_default())
    }

    /// Only what says the clips of its lines, of a view that nobody gets to see.
    pub(crate) fn into_lists(self) -> BTreeMap<String, Listed> {
        let handlers = &mut Vec::new();
        let mut to = Sending { handlers, lists: Some(BTreeMap::new()), is_shown: false };
        self.sent(&mut to);
        to.lists.unwrap_or_default()
    }

    /// Views in each other are sent in each other, and an add-on has little stack. So this and
    /// [`Inside::sent`] hold no more than they need meanwhile: what takes room is done in a function
    /// that has ended by then ([`drawn`], [`Inside::begun`]), and the node lies on the heap.
    fn sent(mut self, to: &mut Sending<'_>) -> Box<Node> {
        let before = (!self.rows.is_empty()).then(|| run::go_to_row(&self.rows));
        let node = match self.component.take() {
            None => self.inside.sent(to),
            Some(component) => {
                let (standing, view) = drawn(component, self.inside);
                let node = view.sent(to);
                run::stood(standing, to.is_shown);
                node
            }
        };
        before.into_iter().for_each(run::leave_row);
        node
    }
}

/// What a component drew, with what whoever uses it `said` of it.
#[inline(never)]
fn drawn(component: Described, said: Box<Inside>) -> (Standing, View) {
    let (standing, mut view) = run::stand(component);
    view.take_on(said, &standing);
    (standing, view)
}

impl Inside {
    fn sent(self: Box<Self>, to: &mut Sending<'_>) -> Box<Node> {
        let (mut own, children, tools) = self.begun(to);
        for child in children {
            add(&mut own.children, child.sent(to));
        }
        for tool in tools {
            add(&mut own.tools, tool.sent(to));
        }
        if let Kind::List { row_height, heights, has_head: true, .. } = &mut own.kind
            && let (Some((_, height)), Some(head)) = (heights.first_mut(), own.children.first())
        {
            *height = head.look.height.unwrap_or(*row_height);
        }
        own
    }

    /// The node without those in it, and the views that make them.
    #[inline(never)]
    fn begun(self: Box<Self>, to: &mut Sending<'_>) -> (Box<Node>, Vec<View>, Vec<View>) {
        let Self {
            kind,
            look,
            children,
            key,
            drawn_by,
            on,
            menu,
            tools,
            handlers,
            lists,
            list,
            made,
            ..
        } = *self;
        if let Some(list) = list {
            list.is_sent();
        }
        let mut own = Node { kind, look: Box::new(look), key, drawn_by, ..Node::default() };
        if let (Some(shows), Some(lists)) = (&mut own.look.shows, lists) {
            match &mut to.lists {
                Some(all) if !shows.key.is_empty() => {
                    all.entry(shows.key.clone()).or_insert(lists);
                }
                _ => shows.clips = lists(),
            }
        }
        if !handlers.is_empty() {
            let first = u32::try_from(to.handlers.len()).unwrap_or(u32::MAX);
            let has_more = handlers.iter().any(Handler::is_a_view);
            to.handlers.extend(handlers);
            own.each_action(&mut |action| *action += first);
            if has_more {
                fill(&mut own.look, to);
                if let Kind::Drawing(drawing) = &mut own.kind {
                    fill_shapes(&mut drawing.shapes, to);
                }
            }
        }
        own.look.menu = entries(menu, to.handlers);
        if let Kind::Menu { entries: all, .. } = &mut own.kind {
            *all = std::mem::take(&mut own.look.menu);
        }
        let on = on.into_iter();
        own.on = on.map(|(on, one)| to.reaction(on, one)).collect();
        own.children.reserve_exact(children.len());
        own.tools.reserve_exact(tools.len());
        if cfg!(debug_assertions) {
            own.source = format!("{}:{}", made.file(), made.line());
        }
        (Box::new(own), children, tools)
    }

    pub(super) fn answers(&mut self, on: On, handler: Handler) {
        match self.on.iter_mut().find(|(own, _)| *own == on) {
            Some((_, own)) => *own = both(own.clone(), handler),
            None => self.on.push((on, handler)),
        }
    }

    /// Takes on what whoever uses a component said of it, where this is what the component drew. What is
    /// said there counts as if it stood behind the words of the component itself.
    fn take_on(&mut self, said: Box<Self>, standing: &Standing) {
        let Self { mut look, children, key, drawn_by, on, menu, tools, handlers, lists, .. } =
            *said;
        // The app tells two apart if any of the components they come from is another one, or was told
        // apart by its author.
        let inner = run::Step::Keyed(&self.key).to_string();
        let is_said_twice = !key.is_empty() && !self.key.is_empty();
        let inner = if is_said_twice { inner.trim_end_matches('/') } else { "" };
        let steps = [&*drawn_by, standing.step(), inner];
        let steps = steps.into_iter().filter(|step| !step.is_empty());
        self.drawn_by = steps.collect::<Vec<_>>().join("/");
        if !key.is_empty() {
            self.key = key;
        }
        // Its numbers go on behind those of the handlers that are there.
        let first = u32::try_from(self.handlers.len()).unwrap_or(u32::MAX);
        self.handlers.extend(handlers);
        look.each_action(&mut |action| *action += first);
        let hands = std::mem::take(&mut look.hands);
        self.make_way(&look);
        self.look.lay(look);
        for hand in hands {
            alive::take_on(Parts { look: &mut self.look, handlers: &mut self.handlers }, hand);
        }
        for (on, handler) in on {
            self.answers(on, handler);
        }
        self.children.extend(children);
        self.menu.extend(menu);
        self.tools.extend(tools);
        self.lists = lists.or_else(|| self.lists.take());
    }

    /// Forgets the views that wait to be sent ([`waits`]) where `look` brings others.
    fn make_way(&mut self, look: &Look) {
        let above = self.look.above.as_ref().filter(|_| look.above.is_some()).map(|own| &own.node);
        let in_hand = self.look.drags_as.as_deref().filter(|_| look.drags_as.is_some());
        for node in above.into_iter().chain(in_hand) {
            if let Some(handler) = waiting(node).and_then(|at| self.handlers.get_mut(at)) {
                drop(handler.take_view());
            }
        }
    }
}

impl Sending<'_> {
    fn reaction(&mut self, on: On, handler: Handler) -> Reaction {
        Reaction { on, action: super::keep(self.handlers, handler) }
    }

    /// Sends the view that waits in the place of `node` ([`waits`]).
    fn fill(&mut self, node: &mut Node) {
        let handler = waiting(node).and_then(|at| self.handlers.get_mut(at));
        if let Some(view) = handler.and_then(Handler::take_view) {
            *node = *view.sent(self);
        }
    }
}

/// Has room for a node on its own stack and not on that of whoever sends it.
#[inline(never)]
fn add(all: &mut Vec<Node>, node: Box<Node>) {
    all.push(*node);
}

/// Stands for `view` in something that is made before the view it is in is sent: it is drawn then.
pub(super) fn waits(view: View, handlers: &mut Vec<Handler>) -> Node {
    let action = super::keep(handlers, Handler::for_view(view));
    Node { on: vec![Reaction { on: On::Arrive, action }], ..Node::default() }
}

/// The place among the handlers of the view that waits in the place of `node`.
fn waiting(node: &Node) -> Option<usize> {
    let [Reaction { action, .. }] = node.on[..] else { return None };
    usize::try_from(action).ok()
}

fn fill(look: &mut Look, to: &mut Sending<'_>) {
    if let Some(above) = &mut look.above {
        to.fill(&mut above.node);
    }
    if let Some(node) = &mut look.drags_as {
        to.fill(node);
    }
}

fn fill_shapes(shapes: &mut [Shape], to: &mut Sending<'_>) {
    for shape in shapes {
        if let Shape::Part(part) = shape {
            fill(&mut part.look, to);
            fill_shapes(&mut part.shapes, to);
        }
    }
}
