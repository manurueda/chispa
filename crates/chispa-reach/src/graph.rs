//! From each piece to all that it can reach.
//!
//! Everything that a piece can call, read or change is named in it: a function that is only given to somebody as a
//! pointer, or that is in the table of a `dyn`, too. So whoever follows all the names finds more than what really runs,
//! and never less.
//!
//! The key of a piece says what is in it and in all that it reaches. It is made from the bottom up. Pieces that reach
//! each other get theirs together, numbered in the order in which one finds them from one of them, so that the key does
//! not depend on where in the files they are.

use std::ops::Range;

use blake3::Hasher;

use crate::Reason;
use crate::pieces::{Kind, To};
use crate::program::{Node, Program, Target};

/// The name of all that a piece is and reaches.
pub(crate) type Key = [u8; 16];

/// Where a node leads.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edge {
    pub to: u32,
    /// Where in the piece, in which way, and how far from the start of the other.
    pub at: u64,
    pub how: u32,
    pub plus: i64,
}

/// All that some nodes reach.
pub(crate) struct Graph {
    /// Where nobody goes on, and what they are does not count.
    ends: Vec<u32>,
    edges: Vec<Edge>,
    /// By node. Nothing for those that nobody has reached.
    ranges: Vec<Option<Range<u32>>>,
}

impl Graph {
    /// One with nothing yet, that never goes on from some nodes.
    pub fn new(ends: &[u32]) -> Self {
        Self { ends: ends.into(), edges: Vec::new(), ranges: Vec::new() }
    }

    /// Adds what some nodes reach.
    pub fn follow(&mut self, program: &mut Program, from: &[u32]) -> Result<(), Reason> {
        let mut waiting = from.to_vec();
        while let Some(node) = waiting.pop() {
            if self.is_there(node) {
                continue;
            }
            let first = self.edges.len();
            if !self.ends.contains(&node) {
                self.look(program, node)?;
            }
            if self.ranges.len() < program.nodes.len() {
                self.ranges.resize(program.nodes.len(), None);
            }
            let end = u32::try_from(self.edges.len()).map_err(|_| "the program is too large")?;
            self.ranges[node as usize] = Some(first as u32..end);
            waiting.extend(self.edges[first..].iter().map(|it| it.to));
        }
        Ok(())
    }

    fn look(&mut self, program: &mut Program, node: u32) -> Result<(), Reason> {
        if let Node::OneOf(_, all) = &program.nodes[node as usize] {
            let edge = |(at, it): (u64, &Target)| Edge { to: it.node, at, how: 0, plus: it.plus as i64 };
            self.edges.extend((0..).zip(all).map(edge));
            return Ok(());
        }
        for number in 0..program.links(node).len() {
            let link = program.links(node)[number];
            if let Some(to) = program.follow(node, &link)? {
                let plus = link.plus.wrapping_add(to.plus as i64);
                self.edges.push(Edge { to: to.node, at: link.at, how: link.how, plus });
            }
        }
        Ok(())
    }

    pub fn is_there(&self, node: u32) -> bool {
        self.ranges.get(node as usize).is_some_and(Option::is_some)
    }

    pub fn edges(&self, node: u32) -> &[Edge] {
        let range = self.ranges.get(node as usize).cloned().flatten().unwrap_or(0..0);
        &self.edges[range.start as usize..range.end as usize]
    }

    /// The nodes that can be reached, in groups that reach each other, and each group after those that it reaches. This
    /// is the algorithm of Tarjan, without recursion, because a program can go very deep.
    ///
    /// Whoever asks can say where nobody goes on.
    pub fn circles(&self, from: &[u32], is_end: &dyn Fn(u32) -> bool) -> Vec<Vec<u32>> {
        let mut walk = Walk {
            graph: self,
            is_end,
            seen: vec![0; self.ranges.len()],
            low: vec![0; self.ranges.len()],
            count: 0,
            open: Vec::new(),
            calls: Vec::new(),
            circles: Vec::new(),
        };
        for node in from {
            walk.from(*node);
        }
        walk.circles
    }
}

struct Walk<'a> {
    graph: &'a Graph,
    is_end: &'a dyn Fn(u32) -> bool,
    /// When each node was found, from 1.
    seen: Vec<u32>,
    /// The first of those found that it can get back to. The largest number once its circle is closed.
    low: Vec<u32>,
    count: u32,
    open: Vec<u32>,
    /// Where we are, and which edge comes next.
    calls: Vec<(u32, u32)>,
    circles: Vec<Vec<u32>>,
}

const CLOSED: u32 = u32::MAX;

impl Walk<'_> {
    fn from(&mut self, node: u32) {
        self.enter(node);
        while let Some((node, next)) = self.calls.pop() {
            let Some(edge) = self.graph.edges(node).get(next as usize) else {
                self.leave(node);
                continue;
            };
            self.calls.push((node, next + 1));
            let to = edge.to as usize;
            if self.seen[to] == 0 {
                self.enter(edge.to);
            } else if self.low[to] != CLOSED {
                self.low[node as usize] = self.low[node as usize].min(self.seen[to]);
            }
        }
    }

    fn enter(&mut self, node: u32) {
        if self.seen[node as usize] != 0 {
            return;
        }
        self.count += 1;
        (self.seen[node as usize], self.low[node as usize]) = (self.count, self.count);
        self.open.push(node);
        // The number after all its edges.
        self.calls.push((node, if (self.is_end)(node) { u32::MAX } else { 0 }));
    }

    fn leave(&mut self, node: u32) {
        let low = self.low[node as usize];
        if low != self.seen[node as usize] {
            // It is in the circle of whoever called it, or in that of somebody before.
            if let Some((parent, _)) = self.calls.last() {
                let parent = &mut self.low[*parent as usize];
                *parent = low.min(*parent);
            }
            return;
        }
        let start = self.open.iter().rposition(|it| *it == node).unwrap_or_default();
        let circle = self.open.split_off(start);
        circle.iter().for_each(|it| self.low[*it as usize] = CLOSED);
        self.circles.push(circle);
    }
}

/// Gives a key to every node of some circles.
pub(crate) fn keys(program: &Program, graph: &Graph, circles: &[Vec<u32>]) -> Vec<Key> {
    let mut keys = vec![Key::default(); program.nodes.len()];
    // The number of each node in the circle that has its turn, from 1. For all the others it is 0.
    let mut numbers = vec![0; program.nodes.len()];
    for circle in circles {
        circle.iter().for_each(|it| keys[*it as usize] = own(program, graph, *it));
        let order = order(graph, circle, &keys, &mut numbers);
        let mut hasher = Hasher::new();
        order.iter().for_each(|it| lead(&mut hasher, *it, graph, &keys, &numbers));
        let all = end(&hasher);
        for node in order {
            let number = std::mem::take(&mut numbers[node as usize]);
            keys[node as usize] = end(Hasher::new().update(&all).update(&number.to_le_bytes()));
        }
    }
    keys
}

/// Puts the nodes of a circle in the order in which one finds them from one of them, and numbers them. They start with
/// the same one each time, if there is one that is like no other.
fn order(graph: &Graph, circle: &[u32], owns: &[Key], numbers: &mut [u32]) -> Vec<u32> {
    const WAITS: u32 = u32::MAX;
    let mut all: Vec<_> = circle.iter().map(|it| (owns[*it as usize], *it)).collect();
    all.sort_unstable();
    let is_alone = |at: &usize| {
        let is_other = |it: Option<&(Key, u32)>| it.is_none_or(|it| it.0 != all[*at].0);
        is_other(at.checked_sub(1).and_then(|it| all.get(it))) && is_other(all.get(at + 1))
    };
    let first = (0..all.len()).find(is_alone).unwrap_or_default();
    circle.iter().for_each(|it| numbers[*it as usize] = WAITS);
    let mut order = vec![all[first].1];
    numbers[order[0] as usize] = 1;
    let mut next = 0;
    while let Some(node) = order.get(next).copied() {
        next += 1;
        for edge in graph.edges(node).iter().filter(|it| it.to != node) {
            if numbers[edge.to as usize] == WAITS {
                order.push(edge.to);
                numbers[edge.to as usize] = order.len() as u32;
            }
        }
    }
    order
}

/// Adds what a node is and where it leads.
fn lead(hasher: &mut Hasher, node: u32, graph: &Graph, keys: &[Key], numbers: &[u32]) {
    hasher.update(&keys[node as usize]);
    for edge in graph.edges(node) {
        // One of the same circle has no key yet, but it has a number.
        match numbers[edge.to as usize] {
            0 => hasher.update(&[0]).update(&keys[edge.to as usize]),
            number => hasher.update(&[1]).update(&number.to_le_bytes()),
        };
    }
}

fn end(hasher: &Hasher) -> Key {
    let mut key = Key::default();
    hasher.finalize_xof().fill(&mut key);
    key
}

/// The name of what a node is, without what it leads to.
fn own(program: &Program, graph: &Graph, node: u32) -> Key {
    if graph.ends.contains(&node) {
        return Key::default();
    }
    let mut hasher = Hasher::new();
    let mut add = |bytes: &[u8]| _ = hasher.update(&(bytes.len() as u64).to_le_bytes()).update(bytes);
    match &program.nodes[node as usize] {
        Node::Outside(name) => {
            add(b"outside");
            add(name.as_bytes());
        }
        Node::OneOf(name, _) => {
            add(b"one of");
            add(name.as_bytes());
        }
        Node::Piece(..) => {
            let Some(piece) = program.piece(node) else { return Key::default() };
            add(&[piece.kind as u8]);
            // Two of them can have the same in them and be two.
            add(program.identity(node).as_bytes());
            // Memory that starts with zeros has nothing in the file but how much it is. Whoever looks through a section
            // notices that too.
            if matches!(piece.kind, Kind::State | Kind::OfThread) || !piece.found_in.is_empty() {
                add(&piece.size.to_le_bytes());
            }
            // This is not in the program, but the linker goes by it.
            add(&piece.align.to_le_bytes());
            add(&[u8::from(piece.stays)]);
            add(piece.found_in.as_bytes());
            let mut from = 0;
            for link in program.links(node) {
                let at = usize::try_from(link.at).unwrap_or(usize::MAX);
                add(piece.bytes.get(from..at.min(piece.bytes.len())).unwrap_or_default());
                from = from.max(at.saturating_add(usize::from(link.hole)));
                // It leads nowhere, so there is no edge that says which number it is.
                if link.to == To::Nowhere {
                    add(&link.how.to_le_bytes());
                    add(&link.plus.to_le_bytes());
                }
            }
            add(piece.bytes.get(from..).unwrap_or_default());
        }
    }
    for edge in graph.edges(node) {
        add(&edge.at.to_le_bytes());
        add(&edge.how.to_le_bytes());
        add(&edge.plus.to_le_bytes());
    }
    end(&hasher)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;
    use crate::Part;

    fn seeds() -> std::ops::Range<u64> {
        let first = chispa_vandal::seed(0);
        first..first + 300
    }

    /// A program where each node is only a name, and leads to the others in this order.
    struct Small {
        names: Vec<String>,
        leads: Vec<Vec<u32>>,
    }

    impl Small {
        /// One that looks random, and is always the same for the same number.
        fn random(seed: u64, count: u32) -> Self {
            let mut state = seed;
            let mut next = |end: u32| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) as u32 % end
            };
            // Some have the same name, as two pieces can have the same in them.
            let names = (0..count).map(|it| format!("{}", if next(5) == 0 { 0 } else { it })).collect();
            let leads = (0..count).map(|_| (0..next(4)).map(|_| next(count)).collect()).collect();
            Self { names, leads }
        }

        /// The same one, with the nodes in another order.
        fn turned(&self, by: u32) -> Self {
            let count = self.names.len() as u32;
            let old = |new: u32| ((new + by) % count) as usize;
            let new = |old: &u32| (old + count - by % count) % count;
            let leads = (0..count).map(|it| self.leads[old(it)].iter().map(new).collect()).collect();
            Self { names: (0..count).map(|it| self.names[old(it)].clone()).collect(), leads }
        }

        fn graph(&self) -> Graph {
            let (mut edges, mut ranges) = (Vec::new(), Vec::new());
            for leads in &self.leads {
                let first = edges.len() as u32;
                edges.extend((0..).zip(leads).map(|(at, to)| Edge { to: *to, at, how: 0, plus: 0 }));
                ranges.push(Some(first..edges.len() as u32));
            }
            Graph { ends: Vec::new(), edges, ranges }
        }

        fn all(&self) -> Vec<u32> {
            (0..self.names.len() as u32).collect()
        }

        fn keys(&self) -> Vec<Key> {
            let (program, graph) = (Program::of_names(&self.names), self.graph());
            keys(&program, &graph, &graph.circles(&self.all(), &|_| false))
        }

        /// All that a node reaches, in the way that nobody can get wrong.
        fn reach(&self, node: u32) -> BTreeSet<u32> {
            let mut reach = BTreeSet::from([node]);
            loop {
                let more: BTreeSet<_> = reach.iter().flat_map(|it| &self.leads[*it as usize]).copied().collect();
                if more.is_subset(&reach) {
                    return reach;
                }
                reach.extend(more);
            }
        }
    }

    /// The key of the function `a` in a program of these files of C.
    fn key_of_a(files: &[String]) -> Key {
        let files: Vec<_> = files.iter().map(|it| crate::testing::object(it)).collect();
        let parts: Vec<_> = files.iter().map(|bytes| Part { path: Path::new("it.o"), bytes }).collect();
        let mut program = Program::new(&parts).unwrap();
        let (from, mut graph) = (program.called("a").unwrap().node, Graph::new(&[]));
        graph.follow(&mut program, &[from]).unwrap();
        keys(&program, &graph, &graph.circles(&[from], &|_| false))[from as usize]
    }

    #[test]
    fn a_circle_has_all_that_reach_each_other_and_comes_after_what_it_reaches() {
        for seed in seeds() {
            let small = Small::random(seed, 12);
            let circles = small.graph().circles(&small.all(), &|_| false);
            let mut before = BTreeSet::new();
            for circle in &circles {
                let reach = small.reach(circle[0]);
                let expected: BTreeSet<_> =
                    reach.iter().copied().filter(|it| small.reach(*it).contains(&circle[0])).collect();
                assert_eq!(circle.iter().copied().collect::<BTreeSet<_>>(), expected, "{seed}");
                before.extend(circle);
                assert!(reach.is_subset(&before), "{seed}");
            }
            assert_eq!(before.len(), 12, "{seed}");
        }
    }

    #[test]
    fn nobody_goes_on_from_an_end() {
        let small = Small { names: vec!["".into(); 4], leads: vec![vec![1], vec![2], vec![0, 3], vec![]] };
        assert_eq!(small.graph().circles(&[0], &|_| false).len(), 2);
        assert_eq!(small.graph().circles(&[0], &|it| it == 1), [vec![1], vec![0]]);
    }

    #[test]
    fn a_long_way_down_is_no_problem() {
        let count = 300_000;
        let leads = (1..=count).map(|it| if it == count { vec![] } else { vec![it] }).collect();
        let small = Small { names: vec!["".into(); count as usize], leads };
        assert_eq!(small.graph().circles(&[0], &|_| false).len(), count as usize);
    }

    #[test]
    fn a_change_shows_in_all_that_reach_it_and_in_nobody_else() {
        for seed in seeds() {
            let mut small = Small::random(seed, 12);
            let (before, changed) = (small.keys(), (seed % 12) as u32);
            small.names[changed as usize] = "another".into();
            for (node, (before, after)) in before.iter().zip(small.keys()).enumerate() {
                let reaches = small.reach(node as u32).contains(&changed);
                assert_eq!(*before != after, reaches, "{seed}: {node} after a change in {changed}");
            }
        }
    }

    /// In the file there is only how much it is.
    #[test]
    fn how_much_memory_there_is_counts_also_if_it_starts_with_zeros() {
        let key = |size: u32| key_of_a(&[format!("static char room[{size}]; char *a(void) {{ return room; }}")]);
        assert_eq!(key(64), key(64));
        assert_ne!(key(64), key(128));
    }

    /// The code is the same, and so is all that it leads to.
    #[test]
    fn how_far_into_something_a_function_looks_counts() {
        let key = |place: u32| {
            key_of_a(&[format!("const int all[4] = {{1, 2, 3, 4}}; const int *a(void) {{ return &all[{place}]; }}")])
        };
        assert_eq!(key(1), key(1));
        assert_ne!(key(1), key(2));
    }

    /// It is up to the linker which one it takes.
    #[test]
    fn if_several_files_have_the_same_name_all_of_them_count() {
        let key = |numbers: [u32; 3]| {
            let one = |it| format!("__attribute__((weak)) int b(void) {{ return {it}; }}");
            let mut files = vec!["int b(void); int a(void) { return b() + 1; }".to_owned()];
            files.extend(numbers.map(one));
            key_of_a(&files)
        };
        let before = key([1, 2, 3]);
        assert_eq!(before, key([1, 2, 3]));
        for after in [[9, 2, 3], [1, 9, 3], [1, 2, 9]] {
            assert_ne!(before, key(after), "{after:?}");
        }
    }

    /// No code says it, and it decides what a panic does. This directive is for the assembler of Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_the_unwinder_reads_of_a_function_counts() {
        let key = |says: &str| key_of_a(&[format!("void a(void) {{ __asm__(\"{says}\"); }}")]);
        assert_eq!(key(""), key(""));
        assert_ne!(key(""), key(".cfi_undefined 3"));
    }

    #[test]
    fn it_does_not_matter_in_which_order_they_are() {
        for seed in seeds() {
            let mut small = Small::random(seed, 12);
            // One that is like no other in each circle is what it takes.
            small.names.iter_mut().enumerate().for_each(|(at, it)| *it = format!("{at}"));
            let (before, by) = (small.keys(), (seed % 12) as u32);
            let after = small.turned(by).keys();
            for (node, after) in after.iter().enumerate() {
                assert_eq!(before[(node + by as usize) % 12], *after, "{seed}");
            }
        }
    }
}
