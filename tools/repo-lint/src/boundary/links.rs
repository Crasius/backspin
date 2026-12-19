//! What a binary links: the graph `cargo tree` prints for the base's packages built together, as
//! the ship builds them, on the Windows target the product ships for, along normal and build
//! edges only ([`TREE_ARGS`]). Dev edges link nothing into a shipped binary, and features
//! another member turns on only for its own build or tests are not in it, which `cargo
//! metadata`'s workspace-wide resolve would add. RL018 and RL019 (module `base`) read it.

use std::collections::{BTreeMap, VecDeque};

use crate::repo::RepoError;

/// The `cargo tree` arguments after the packages (`-p <root>` each): normal and build edges, the
/// shipped target and a depth before each line.
pub const TREE_ARGS: &[&str] = &[
    "-e",
    "normal,build",
    "--target",
    "x86_64-pc-windows-msvc",
    "--prefix",
    "depth",
    "--format",
    TREE_FORMAT,
];
/// The line format [`Links::parse`] reads.
pub const TREE_FORMAT: &str = "{p}";

/// One package of the resolved graph.
#[derive(Debug, Clone)]
struct Node {
    name: String,
    /// The package ids it links: its normal and build dependencies.
    linked: Vec<String>,
}

/// The resolved graph, keyed by package id.
#[derive(Debug, Clone, Default)]
pub struct Links {
    nodes: BTreeMap<String, Node>,
}

/// One package a root links, directly or through others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    pub name: String,
    /// The shortest chain of package names from the root to this package, both included.
    pub chain: Vec<String>,
    /// The packages in the root's closure (the root included) that link this one directly.
    pub dependents: Vec<String>,
}

impl Links {
    /// The graph of `cargo tree` output in the form [`TREE_FORMAT`] asks for: per line the depth
    /// and the package (`name vX.Y.Z`, a path after it for a member), with ` (*)` when the
    /// package's subtree was printed before. A line's parent is the nearest
    /// line above it with a smaller depth.
    pub fn parse(text: &str) -> Result<Links, RepoError> {
        let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
        let mut stack: Vec<String> = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let digits = line.find(|c: char| !c.is_ascii_digit()).unwrap_or(line.len());
            let depth: usize = line
                .get(..digits)
                .and_then(|depth| depth.parse().ok())
                .ok_or_else(|| RepoError(format!("cargo tree: no depth in {line:?}")))?;
            let package = line.get(digits..).unwrap_or_default().trim_end_matches(" (*)");
            let mut words = package.split_whitespace();
            let name = words.next().unwrap_or_default().to_owned();
            let id = format!("{name} {}", words.next().unwrap_or_default());
            nodes.entry(id.clone()).or_insert_with(|| Node { name, linked: Vec::new() });
            stack.truncate(depth);
            if let Some(parent) = stack.last()
                && let Some(parent) = nodes.get_mut(parent)
                && !parent.linked.contains(&id)
            {
                parent.linked.push(id.clone());
            }
            stack.push(id);
        }
        Ok(Links { nodes })
    }

    /// Every package the member named `root` links, the root itself left out, in the order a
    /// breadth-first walk meets them. Empty when the graph holds no such member.
    pub fn linked_by(&self, root: &str) -> Vec<Linked> {
        let Some(start) = self.nodes.iter().find(|(_, node)| node.name == root).map(|(id, _)| id)
        else {
            return Vec::new();
        };
        let mut parent: BTreeMap<&str, Option<&str>> = BTreeMap::from([(start.as_str(), None)]);
        let mut order = Vec::new();
        let mut queue = VecDeque::from([start.as_str()]);
        while let Some(id) = queue.pop_front() {
            order.push(id);
            for next in self.nodes.get(id).map(|node| node.linked.as_slice()).unwrap_or_default() {
                if !parent.contains_key(next.as_str()) && self.nodes.contains_key(next) {
                    parent.insert(next, Some(id));
                    queue.push_back(next);
                }
            }
        }
        let name = |id: &str| self.nodes.get(id).map_or(id, |node| node.name.as_str()).to_owned();
        order
            .iter()
            .skip(1)
            .map(|&id| {
                let mut chain = vec![name(id)];
                let mut at = id;
                while let Some(Some(up)) = parent.get(at) {
                    chain.push(name(up));
                    at = up;
                }
                chain.reverse();
                let dependents = order
                    .iter()
                    .filter(|&&from| {
                        self.nodes
                            .get(from)
                            .is_some_and(|node| node.linked.iter().any(|to| to == id))
                    })
                    .map(|&from| name(from))
                    .collect();
                Linked { name: name(id), chain, dependents }
            })
            .collect()
    }
}

#[cfg(test)]
impl Links {
    /// A graph from `(name, linked names)`; the name is the id.
    pub fn of(packages: &[(&str, &[&str])]) -> Links {
        let nodes = packages
            .iter()
            .map(|&(name, linked)| {
                let linked = linked.iter().map(|item| (*item).to_owned()).collect();
                (name.to_owned(), Node { name: name.to_owned(), linked })
            })
            .collect();
        Links { nodes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two roots; `c` is printed twice, the second time deduplicated; `f` comes in only below
    /// `bsp-recorder`.
    const TREE: &str = "0bsp-app v0.1.0 (D:/r/crates/bsp-app)\n\
        1b v1.0.0\n\
        2c v2.0.0\n\
        3d v0.1.0\n\
        1e v1.0.0\n\
        2c v2.0.0 (*)\n\
        \n\
        0bsp-recorder v0.1.0 (D:/r/crates/bsp-recorder)\n\
        1f v1.0.0\n";

    #[test]
    fn reads_depths_and_deduplicated_lines_and_names_the_shortest_chain() {
        let links = Links::parse(TREE).unwrap();
        let linked = links.linked_by("bsp-app");
        let names: Vec<&str> = linked.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["b", "e", "c", "d"]);
        let c = linked.iter().find(|l| l.name == "c").unwrap();
        assert_eq!(c.chain, ["bsp-app", "b", "c"]);
        assert_eq!(c.dependents, ["b", "e"]);
        let recorder: Vec<String> =
            links.linked_by("bsp-recorder").into_iter().map(|l| l.name).collect();
        assert_eq!(recorder, ["f"]);
        assert_eq!(links.linked_by("nobody"), Vec::new());
    }

    #[test]
    fn a_line_without_a_depth_is_an_error() {
        assert!(Links::parse("bsp-app v0.1.0\n").is_err());
        assert_eq!(Links::parse("").unwrap().linked_by("bsp-app"), Vec::new());
    }
}
