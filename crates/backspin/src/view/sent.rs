//! A view on its way to the app: its components are drawn, its handlers get their numbers.

use std::collections::BTreeMap;

use backspin_contract::drawing::Shape;
use backspin_contract::view::{Kind, Look, Node, On, Reaction};

use super::{Inside, View};
use crate::action::{Handler, Listed, both};
use crate::run::{self, Described};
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
        self.sent(&mut Sending { handlers, lists: None, is_shown: true })
    }

    /// The same, and apart from it what says the clips of its lines, by their keys.
    pub(crate) fn into_node_with_lists(
        self,
        handlers: &mut Vec<Handler>,
    ) -> (Node, BTreeMap<String, Listed>) {
        let mut to = Sending { handlers, lists: Some(BTreeMap::new()), is_shown: true };
        let node = self.sent(&mut to);
        (node, to.lists.unwrap_or_default())
    }

    /// Only what says the clips of its lines, of a view that nobody gets to see.
    pub(crate) fn into_lists(self) -> BTreeMap<String, Listed> {
        let handlers = &mut Vec::new();
        let mut to = Sending { handlers, lists: Some(BTreeMap::new()), is_shown: false };
        self.sent(&mut to);
        to.lists.unwrap_or_default()
    }

    fn sent(mut self, to: &mut Sending<'_>) -> Node {
        let row = std::mem::take(&mut self.row);
        let id = self.component.as_ref().filter(|_| self.key.is_empty()).and_then(Described::key);
        let key = id.as_ref().unwrap_or(&self.key);
        let is_known = !row.is_empty() && !key.is_empty();
        if is_known {
            run::begin_row(row, key);
        }
        let node = match self.component.take() {
            None => self.inside.sent(to),
            Some(component) => {
                let (standing, view) = run::stand(component);
                let mut node = view.sent(to);
                let name = run::stood(standing, to.is_shown);
                self.inside.lay_over(&mut node, name, to);
                node
            }
        };
        if is_known {
            run::end_row();
        }
        node
    }
}

impl Inside {
    fn sent(self: Box<Self>, to: &mut Sending<'_>) -> Node {
        let Self { kind, look, children, key, on, menu, tools, handlers, lists, made, .. } = *self;
        let mut own = Node { kind, look: Box::new(look), key, ..Node::default() };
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
        own.children = children.into_iter().map(|child| child.sent(to)).collect();
        own.tools = tools.into_iter().map(|tool| tool.sent(to)).collect();
        if let Kind::List { row_height, heights, has_head: true, .. } = &mut own.kind
            && let (Some((_, height)), Some(head)) = (heights.first_mut(), own.children.first())
        {
            *height = head.look.height.unwrap_or(*row_height);
        }
        if cfg!(debug_assertions) {
            own.source = format!("{}:{}", made.file(), made.line());
        }
        own
    }

    /// Lays what whoever uses a component said of it over what the component drew, `name` in the view.
    fn lay_over(self: Box<Self>, node: &mut Node, name: String, to: &mut Sending<'_>) {
        let Node { look, on, children, tools, key, .. } = self.sent(to);
        node.key = if key.is_empty() { name } else { key };
        if *look != Look::default() {
            node.look.lay(*look);
        }
        node.children.extend(children);
        node.tools.extend(tools);
        for Reaction { on, action } in on {
            let Some(own) = node.on.iter_mut().find(|own| own.on == on) else {
                node.on.push(Reaction { on, action });
                continue;
            };
            // One view has one handler for each thing a user does.
            let handler = |action: u32| to.handlers.get(action as usize).cloned();
            if let (Some(first), Some(second)) = (handler(own.action), handler(action)) {
                own.action = to.reaction(on, both(first, second)).action;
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
        let [Reaction { action, .. }] = node.on[..] else { return };
        let view = self.handlers.get_mut(action as usize).and_then(Handler::take_view);
        if let Some(view) = view {
            *node = view.sent(self);
        }
    }
}

/// Stands for `view` in something that is made before the view it is in is sent: it is drawn then.
pub(super) fn waits(view: View, handlers: &mut Vec<Handler>) -> Node {
    let action = super::keep(handlers, Handler::for_view(view));
    Node { on: vec![Reaction { on: On::Arrive, action }], ..Node::default() }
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
