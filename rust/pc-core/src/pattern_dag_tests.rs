use super::*;
use crate::queue_codec::encode_queue_ascii;

fn solver(height: u8) -> PcSolver {
    let mut solver = PcSolver::new(height);
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../wasm/legal_boards_4.lgb"
    ))
    .unwrap();
    assert!(solver.load_legal_pack(&bytes));
    solver
}

fn compare_sizes(old: &PatternStats, new: &PatternStats, nodes: usize, edges: usize) {
    assert_eq!((new.nodes_compacted, new.edges_compacted), (nodes, edges));
    assert!(nodes <= new.nodes_built && edges <= new.edges_built);
    assert_eq!(new.peak_nodes, new.nodes_built);
    assert_eq!(new.peak_edges, new.edges_built);
    assert!(new.peak_nodes <= old.nodes_built);
    assert!(new.peak_edges <= old.edges_built);
    for (before, after) in old.layers.iter().zip(&new.layers) {
        assert!(after.states <= before.states);
        assert!(after.edges <= before.edges);
        assert!(after.boards <= after.states);
        assert!(after.candidates >= after.boards);
        assert!(after.states + (after.candidates - after.boards) <= before.states);
    }
    assert!(new.stage7_boards <= old.layers[3].states);
}

fn paths(dag: &FlatDag, ids: &[u32], height: u8, board: u64) -> FastMap<CompactSolution, Vec<u64>> {
    let mut paths = FastMap::default();
    let cleared_rows = crate::dag::full_row_mask(board, height);
    for &id in ids {
        collect_flat_dag_paths(
            height,
            board,
            dag,
            id,
            DagPathState {
                depth: 0,
                cleared_rows,
                compact: CompactSolution::default(),
                order: 0,
            },
            &mut paths,
        );
    }
    paths
}

fn orders(dag: &ExistDag, ids: &[u32]) -> Vec<FastSet<u64>> {
    ids.iter()
        .map(|&id| {
            let mut orders = FastSet::default();
            collect_exist_dag_orders(dag, id, 0, 0, &mut orders);
            orders
        })
        .collect()
}

#[test]
fn compact_nonmonotonic_ranges_keeps_paths_and_orders() {
    let mut solver = PcSolver::new(2);
    let board = full_board(2) ^ 0x3f ^ (0x3f << 10);
    let bits = ["OII", "JJJ", "OOO"].map(|q| encode_queue_ascii(q).unwrap());
    let roots = PcSolver::pattern_multiset_roots(&bits, &[3; 3], 3, false);
    let (mut flat, mut ids, _) = solver.legacy_multiset_dag(board, &roots).unwrap();
    let before = paths(&flat, &ids, 2, board);
    assert!(before.len() > 1);
    assert!(flat.productive.contains(&1));
    // Reverse physical range order without changing a single outgoing list.
    flat.edges.reverse();
    for node in &mut flat.nodes {
        node.edge_start = flat.edges.len() as u32 - node.edge_start - node.edge_len;
        flat.edges[node.edge_start as usize..(node.edge_start + node.edge_len) as usize].reverse();
    }
    assert!(flat.nodes[ids[0] as usize].edge_start > flat.nodes[ids[1] as usize].edge_start);
    flat.compact(&mut ids);
    assert!(flat.productive.iter().all(|&p| p == 2));
    assert_eq!(paths(&flat, &ids, 2, board), before);

    let (mut exist, mut ids, _) = solver.legacy_existence_dag(board, &roots).unwrap();
    let before = orders(&exist, &ids);
    assert!(exist.productive.contains(&1));
    let base = crate::dag::EXIST_STATIC_EDGE_COUNT;
    exist.edges[base..].reverse();
    for node in &mut exist.nodes[EXIST_STATIC_NODE_COUNT as usize..] {
        node.edge_start = (base + exist.edges.len()) as u32 - node.edge_start - node.edge_len;
        exist.edges[node.edge_start as usize..(node.edge_start + node.edge_len) as usize].reverse();
    }
    assert!(exist.nodes[ids[0] as usize].edge_start > exist.nodes[ids[1] as usize].edge_start);
    exist.compact(&mut ids);
    assert!(exist.productive.iter().all(|&p| p == 2));
    assert_eq!(orders(&exist, &ids), before);
}

fn compare(solver: &mut PcSolver, board: u64, queues: &[&str], hold: bool) -> (usize, usize) {
    let height = solver.height;
    let req = (height * 10 - board.count_ones() as u8) / 4;
    let bits: Vec<_> = queues
        .iter()
        .map(|q| encode_queue_ascii(q).unwrap())
        .collect();
    let lens: Vec<_> = queues.iter().map(|q| q.len() as u8).collect();
    let roots = PcSolver::pattern_multiset_roots(&bits, &lens, req, hold);
    assert!(!roots.is_empty());
    let board = normalize_after_placement(board, height);
    let (old, ids, counts) = solver.legacy_multiset_dag(board, &roots).unwrap();
    let stats = std::mem::take(&mut solver.pattern_stats);
    let (new, new_ids, new_counts) = solver
        .build_multiset_dag(board, &roots, &[u32::MAX; 16])
        .unwrap();
    assert_eq!(counts, new_counts);
    assert_eq!(
        paths(&old, &ids, height, board),
        paths(&new, &new_ids, height, board)
    );
    compare_sizes(
        &stats,
        &solver.pattern_stats,
        new.nodes.len(),
        new.edges.len(),
    );
    let sizes = (old.nodes.len(), old.edges.len());
    let (old, ids, counts) = solver.legacy_existence_dag(board, &roots).unwrap();
    let stats = std::mem::take(&mut solver.pattern_stats);
    let (new, new_ids, new_counts) = solver.build_existence_dag(board, &roots).unwrap();
    assert_eq!(counts, new_counts);
    assert_eq!(orders(&old, &ids), orders(&new, &new_ids));
    compare_sizes(
        &stats,
        &solver.pattern_stats,
        new.nodes.len(),
        new.edges.len(),
    );
    sizes
}

#[test]
fn bounded_by_legacy_across_heights_holds_and_oracle_boundaries() {
    let mut pruned = 0;
    for height in 2..=6 {
        let mut solver = solver(height);
        for hold in [false, true] {
            for rows in 2..=height.min(4) {
                let holes = (0..rows).fold(0, |acc, y| acc | (15u64 << ((height - 1 - y) * 10)));
                let board = full_board(height) ^ holes;
                compare(
                    &mut solver,
                    board,
                    &["IIIIJ", "OOOOJ", "JILOT", "TSSZJ"],
                    hold,
                );
                pruned += solver.pattern_stats.stage7_pruned;
            }
            if height >= 5 {
                compare(
                    &mut solver,
                    0x23fcfe3f0fc3f | (full_board(height) ^ full_board(5)),
                    &["OJJJI", "JJOJL"],
                    hold,
                );
            }
        }
    }
    assert!(pruned > 0);
    let mut bare = PcSolver::new(4);
    let holes = (0..4).fold(0, |acc, y| acc | (15u64 << (y * 10)));
    compare(&mut bare, full_board(4) ^ holes, &["OOOOI", "IIIIO"], true);
    assert_eq!(bare.pattern_stats.stage7_pruned, 0);
}

#[test]
fn sparse_six_line_roots_never_mix_piece_counts() {
    let mut solver = solver(6);
    let board = full_board(6) ^ (0..6).fold(0, |acc, y| acc | (15u64 << (y * 10)));
    let queues = [
        "IIIIII", "JJJJJJ", "LLLLLL", "OOOOOO", "SSSSSS", "TTTTTT", "ZZZZZZ",
    ];
    assert_eq!(compare(&mut solver, board, &queues, false), (1518, 2070));
    solver.set_pattern_dag_limits(1518, 2070);
    let bits = queues.map(|q| encode_queue_ascii(q).unwrap());
    let rows = solver
        .enumerate_pc_path_packed(board, &bits, &[6; 7], false)
        .unwrap();
    assert_eq!(rows.len(), 4);
}

#[test]
fn partial_pairs_only_charge_final_edges() {
    let mut solver = solver(5);
    for (board, queue, cap, peak) in [
        (0x23fcfe3f0fc3f, "OJJJ", 117, 117),
        (0x7f9fc7f9fe7f, "JJJ", 99, 100),
    ] {
        let bits = [encode_queue_ascii(queue).unwrap()];
        let req = queue.len() as u8;
        let roots = PcSolver::pattern_multiset_roots(&bits, &[req], req, false);
        solver.set_pattern_dag_limits(1000, 1000);
        let (old, _, _) = solver.legacy_existence_dag(board, &roots).unwrap();
        assert_eq!(old.edges.len(), cap);
        assert_eq!(solver.pattern_stats.peak_edges, peak);
        solver.set_pattern_dag_limits(1000, cap);
        let mut out = [0];
        solver
            .can_pc_pattern_many_packed(board, &bits, &[req], false, &mut out)
            .unwrap();
        assert_eq!(out, [1]);
        assert_eq!(solver.pattern_stats.peak_edges, cap);
        assert_eq!(solver.pattern_stats.edges_built, cap);
        if req == 3 {
            assert_eq!(solver.pattern_stats.nodes_built, 78);
            assert_eq!(solver.pattern_stats.layers[2].states, 0);
        }
        solver.set_pattern_dag_limits(1000, cap - 1);
        assert_eq!(
            solver.can_pc_pattern_many_packed(board, &bits, &[req], false, &mut out),
            Err(PatternRunError::DagLimitExceeded)
        );
    }
}
