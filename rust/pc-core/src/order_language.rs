//! Canonical acyclic successful-order language. Geometry paths with identical
//! suffix languages share one node. IDs 0/1 mean empty language/empty word.
use crate::{
    FastMap,
    dag::{ExistDag, FlatDag, TERMINAL_NODE, is_terminal_node},
};

pub struct OrderLanguage {
    node_budget: usize,
    pub children: Vec<[u32; 7]>,
    intern: FastMap<[u32; 7], u32>,
    unions: FastMap<(u32, u32), u32>,
}
impl OrderLanguage {
    pub fn new(node_budget: usize) -> Self {
        Self {
            node_budget,
            children: vec![[0; 7]; 2],
            intern: FastMap::default(),
            unions: FastMap::default(),
        }
    }
    pub fn prepend(&mut self, piece: usize, suffix: u32) -> Option<u32> {
        let mut children = [0; 7];
        children[piece] = suffix;
        self.node(children)
    }
    pub fn counts(&self) -> Vec<u64> {
        let mut counts = vec![0u64; self.children.len()];
        counts[1] = 1;
        // Interned nodes only reference previously created suffix nodes.
        for id in 2..self.children.len() {
            counts[id] = self.children[id].iter().fold(0u64, |sum, &child| {
                sum.saturating_add(counts[child as usize])
            });
        }
        counts
    }
    pub fn words(&self, root: u32) -> Vec<u64> {
        fn visit(
            language: &OrderLanguage,
            id: u32,
            depth: u32,
            prefix: u64,
            output: &mut Vec<u64>,
        ) {
            if id == 0 {
                return;
            }
            if id == 1 {
                output.push(prefix);
                return;
            }
            for piece in 0..7 {
                visit(
                    language,
                    language.children[id as usize][piece],
                    depth + 1,
                    prefix | ((piece as u64) << (depth * 3)),
                    output,
                );
            }
        }
        let mut words = Vec::new();
        visit(self, root, 0, 0, &mut words);
        words.sort_unstable();
        words
    }

    pub fn node(&mut self, children: [u32; 7]) -> Option<u32> {
        if children == [0; 7] {
            return Some(0);
        }
        if let Some(&id) = self.intern.get(&children) {
            return Some(id);
        }
        if self.children.len() >= self.node_budget {
            return None;
        }
        let id = self.children.len() as u32;
        self.children.push(children);
        self.intern.insert(children, id);
        Some(id)
    }
    pub fn union(&mut self, a: u32, b: u32) -> Option<u32> {
        if a == b || b == 0 {
            return Some(a);
        }
        if a == 0 {
            return Some(b);
        }
        // Each geometry layer has a fixed remaining word length.
        debug_assert!(a > 1 && b > 1);
        let key = (a.min(b), a.max(b));
        if let Some(&id) = self.unions.get(&key) {
            return Some(id);
        }
        if self.unions.len() >= 1_000_000 {
            return None;
        }
        let mut children = [0; 7];
        for (p, child) in children.iter_mut().enumerate() {
            *child = self.union(self.children[a as usize][p], self.children[b as usize][p])?;
        }
        let id = self.node(children)?;
        self.unions.insert(key, id);
        Some(id)
    }
    fn suffix_exist(&mut self, dag: &ExistDag, id: u32, memo: &mut [u32]) -> Option<u32> {
        if id == TERMINAL_NODE {
            return Some(1);
        }
        if dag.productive[id as usize] != 2 {
            return Some(0);
        }
        if memo[id as usize] != u32::MAX {
            return Some(memo[id as usize]);
        }
        let mut children = [0; 7];
        for edge in dag.edges(id) {
            let suffix = self.suffix_exist(dag, edge.next, memo)?;
            let p = edge.piece as usize;
            children[p] = self.union(children[p], suffix)?;
        }
        let node = self.node(children)?;
        memo[id as usize] = node;
        Some(node)
    }
    pub(crate) fn path_count_exist(dag: &ExistDag, roots: &[u32]) -> u64 {
        fn visit(dag: &ExistDag, node: u32, memo: &mut [u64]) -> u64 {
            if node == TERMINAL_NODE {
                return 1;
            }
            if dag.productive[node as usize] != 2 {
                return 0;
            }
            if memo[node as usize] != u64::MAX {
                return memo[node as usize];
            }
            let count = dag.edges(node).iter().fold(0u64, |sum, edge| {
                sum.saturating_add(visit(dag, edge.next, memo))
                    .min(1_000_000_000)
            });
            memo[node as usize] = count;
            count
        }
        let mut memo = vec![u64::MAX; dag.nodes.len()];
        roots.iter().fold(0u64, |sum, &root| {
            sum.saturating_add(visit(dag, root, &mut memo))
                .min(1_000_000_000)
        })
    }
    pub(crate) fn build_exist(
        dag: &ExistDag,
        roots: &[u32],
        node_budget: usize,
    ) -> Option<(Self, u32)> {
        let mut language = Self::new(node_budget);
        let mut memo = vec![u32::MAX; dag.nodes.len()];
        let mut root = 0;
        for &id in roots {
            let suffix = language.suffix_exist(dag, id, &mut memo)?;
            root = language.union(root, suffix)?;
        }
        language.intern = FastMap::default();
        language.unions = FastMap::default();
        Some((language, root))
    }
    pub(crate) fn build_separate_exist(
        dag: &ExistDag,
        roots: &[u32],
        node_budget: usize,
    ) -> Option<(Self, Vec<u32>)> {
        let mut language = Self::new(node_budget);
        let mut memo = vec![u32::MAX; dag.nodes.len()];
        let mut output = Vec::with_capacity(roots.len());
        for &root in roots {
            output.push(language.suffix_exist(dag, root, &mut memo)?);
        }
        language.intern = FastMap::default();
        language.unions = FastMap::default();
        Some((language, output))
    }
    pub(crate) fn path_counts_for_roots(dag: &FlatDag, roots: &[u32]) -> Vec<u64> {
        fn visit(dag: &FlatDag, node: u32, memo: &mut [u64]) -> u64 {
            if is_terminal_node(node) {
                return 1;
            }
            if dag.productive[node as usize] != 2 {
                return 0;
            }
            if memo[node as usize] != u64::MAX {
                return memo[node as usize];
            }
            let count = dag.edges(node).iter().fold(0u64, |sum, edge| {
                sum.saturating_add(visit(dag, edge.next, memo))
                    .min(1_000_000_000)
            });
            memo[node as usize] = count;
            count
        }
        let mut memo = vec![u64::MAX; dag.nodes.len()];
        roots
            .iter()
            .map(|&root| visit(dag, root, &mut memo))
            .collect()
    }
    pub(crate) fn path_count(dag: &FlatDag, roots: &[u32]) -> u64 {
        Self::path_counts_for_roots(dag, roots)
            .into_iter()
            .fold(0u64, |sum, c| sum.saturating_add(c).min(1_000_000_000))
    }
}
