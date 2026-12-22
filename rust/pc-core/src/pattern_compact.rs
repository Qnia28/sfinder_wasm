use super::*;
use crate::dag::{EXIST_STATIC_EDGE_COUNT, is_terminal_node};

impl FlatDag {
    pub(super) fn compact(&mut self, roots: &mut [u32]) {
        compact(
            &mut self.nodes,
            &mut self.edges,
            &mut self.productive,
            roots,
            (0, 0),
            |mut edge, remap| {
                if !is_terminal_node(edge.next) {
                    edge.next = remap[edge.next as usize];
                    if edge.next == u32::MAX {
                        return None;
                    }
                }
                Some(edge)
            },
        );
    }
}

impl ExistDag {
    pub(super) fn compact(&mut self, roots: &mut [u32]) {
        compact(
            &mut self.nodes,
            &mut self.edges,
            &mut self.productive,
            roots,
            (EXIST_STATIC_NODE_COUNT as usize, EXIST_STATIC_EDGE_COUNT),
            |edge, remap| {
                if edge.next() == TERMINAL_NODE {
                    return Some(edge);
                }
                let next = remap[edge.next() as usize];
                (next != u32::MAX).then(|| ExistEdge::new(next, edge.piece()))
            },
        );
    }
}

fn compact<E: Copy>(
    nodes: &mut Vec<FlatDagNode>,
    edges: &mut Vec<E>,
    productive: &mut Vec<u8>,
    roots: &mut [u32],
    (static_nodes, static_edges): (usize, usize),
    rewrite: impl Fn(E, &[u32]) -> Option<E>,
) {
    let live = productive.iter().filter(|&&p| p == 2).count();
    if live == nodes.len() {
        return;
    }
    let mut remap = vec![u32::MAX; nodes.len()];
    let mut ids = Vec::with_capacity(live - static_nodes);
    for (i, slot) in remap[..static_nodes].iter_mut().enumerate() {
        *slot = i as u32;
    }
    for old in static_nodes..nodes.len() {
        if productive[old] == 2 {
            remap[old] = (static_nodes + ids.len()) as u32;
            ids.push(old as u32);
        }
    }

    // IDs follow discovery, but edge ranges follow board expansion. Reading
    // ranges in storage order keeps the write cursor behind the read cursor.
    ids.sort_unstable_by_key(|&id| nodes[id as usize].edge_start);
    let mut write = static_edges;
    for &old in &ids {
        let meta = &mut nodes[old as usize];
        let start = meta.edge_start as usize;
        debug_assert!(write <= start);
        meta.edge_start = write as u32;
        for read in start..start + meta.edge_len as usize {
            if let Some(edge) = rewrite(edges[read], &remap) {
                edges[write] = edge;
                write += 1;
            }
        }
        meta.edge_len = write as u32 - meta.edge_start;
    }
    drop(ids);
    for old in static_nodes..nodes.len() {
        if productive[old] == 2 {
            nodes[remap[old] as usize] = nodes[old];
        }
    }
    for id in roots {
        *id = remap[*id as usize];
    }
    drop(remap);
    nodes.truncate(live);
    nodes.shrink_to_fit();
    edges.truncate(write);
    edges.shrink_to_fit();
    productive.truncate(live);
    productive.fill(2);
    productive.shrink_to_fit();
}
