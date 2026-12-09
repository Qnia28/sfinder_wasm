use pc_core::{PcSolver, Piece};
use std::fs;
use std::path::PathBuf;

fn pack_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../wasm/legal_boards_4.lgb")
}

fn decode_delta(payload: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut prev = 0u64;
    while pos < payload.len() {
        let mut shift = 0;
        let mut d = 0u64;
        loop {
            let b = payload[pos];
            pos += 1;
            d |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        prev += d;
        out.push(prev);
    }
    out
}

fn legal_stage(pack: &[u8], wanted: u8) -> Vec<u64> {
    assert!(pack.starts_with(b"LGB2"));
    let mut pos = 5usize;
    for _ in 0..pack[4] {
        let stage = pack[pos];
        pos += 1;
        let len = u32::from_le_bytes(pack[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        let end = pos + len;
        if stage == wanted {
            return decode_delta(&pack[pos..end]);
        }
        pos = end;
    }
    Vec::new()
}

fn without_oracle(pack: &[u8]) -> Vec<u8> {
    assert!(pack.starts_with(b"LGB2"));
    let mut pos = 5usize;
    for _ in 0..pack[4] {
        pos += 1;
        let len = u32::from_le_bytes(pack[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4 + len;
    }
    let mut out = pack[..pos].to_vec();
    out[..4].copy_from_slice(b"LGB1");
    out
}

fn signatures(mut values: Vec<pc_core::Solution>) -> Vec<([u64; 7], u32)> {
    let mut out: Vec<_> = values.drain(..).map(|x| (x.masks, x.order_count)).collect();
    out.sort_unstable();
    out
}

#[test]
fn lgb2_counts_oracles_and_hybrid_memory() {
    let pack = fs::read(pack_path()).unwrap();
    let mut solver = PcSolver::new(4);
    assert!(solver.load_legal_pack(&pack));
    assert_eq!(solver.legal_pack_version(), 2);
    assert_eq!(
        [7, 8, 9, 10].map(|stage| solver.legal_count(stage)),
        [2_015_406, 24_748, 100, 1]
    );
    assert_eq!(solver.stage8_oracle_entries(), 24_748 * 7);
    assert_eq!(solver.stage9_oracle_entries(), 100 * 7);
    // The old all-5-byte representation used >10 MiB for these stages.  The
    // stage-7 prefix/suffix table plus both late oracles stays below 7 MiB.
    assert!(
        solver.legal_memory_bytes() < 7_000_000,
        "{}",
        solver.legal_memory_bytes()
    );
}

#[test]
fn stage9_finisher_oracle_matches_legacy_for_every_board_and_piece() {
    let pack = fs::read(pack_path()).unwrap();
    let legacy = without_oracle(&pack);
    let boards = legal_stage(&pack, 9);
    assert_eq!(boards.len(), 100);
    let mut fast = PcSolver::new(4);
    let mut old = PcSolver::new(4);
    assert!(fast.load_legal_pack(&pack));
    assert!(old.load_legal_pack(&legacy));
    for board in boards {
        for piece in Piece::ALL {
            let queue = [piece];
            assert_eq!(
                fast.can_pc(board, &queue, false),
                old.can_pc(board, &queue, false),
                "can_pc board={board:x} piece={piece:?}"
            );
            assert_eq!(
                signatures(fast.enumerate_pc(board, &queue, false)),
                signatures(old.enumerate_pc(board, &queue, false)),
                "enumerate board={board:x} piece={piece:?}"
            );
        }
    }
}

#[test]
fn stage8_pair_oracle_matches_legacy_with_and_without_hold() {
    let pack = fs::read(pack_path()).unwrap();
    let legacy = without_oracle(&pack);
    let boards = legal_stage(&pack, 8);
    assert_eq!(boards.len(), 24_748);
    let mut fast = PcSolver::new(4);
    let mut old = PcSolver::new(4);
    assert!(fast.load_legal_pack(&pack));
    assert!(old.load_legal_pack(&legacy));
    for &board in boards.iter().step_by(257) {
        for first in Piece::ALL {
            for second in Piece::ALL {
                let queue = [first, second];
                for hold in [false, true] {
                    assert_eq!(
                        fast.can_pc(board, &queue, hold),
                        old.can_pc(board, &queue, hold),
                        "board={board:x} queue={first:?}{second:?} hold={hold}"
                    );
                }
            }
        }
    }
}

#[test]
fn stage8_enumeration_geometry_matches_legacy_sample() {
    let pack = fs::read(pack_path()).unwrap();
    let legacy = without_oracle(&pack);
    let boards = legal_stage(&pack, 8);
    let mut fast = PcSolver::new(4);
    let mut old = PcSolver::new(4);
    assert!(fast.load_legal_pack(&pack));
    assert!(old.load_legal_pack(&legacy));
    let pairs = [
        [Piece::I, Piece::T],
        [Piece::J, Piece::L],
        [Piece::O, Piece::S],
        [Piece::T, Piece::Z],
    ];
    for &board in boards.iter().step_by(1237) {
        for queue in pairs {
            assert_eq!(
                signatures(fast.enumerate_pc(board, &queue, true)),
                signatures(old.enumerate_pc(board, &queue, true)),
                "board={board:x} queue={queue:?}"
            );
        }
    }
}

// Mirrors the JS tail pack used by tall solvers without a donor: stages 8+
// plus both late oracles.
fn tail_pack(pack: &[u8]) -> Vec<u8> {
    assert!(pack.starts_with(b"LGB2"));
    let mut stages = Vec::new();
    let mut kept = 0u8;
    let mut pos = 5usize;
    for _ in 0..pack[4] {
        let len = u32::from_le_bytes(pack[pos + 1..pos + 5].try_into().unwrap()) as usize;
        if pack[pos] >= 8 {
            stages.extend_from_slice(&pack[pos..pos + 5 + len]);
            kept += 1;
        }
        pos += 5 + len;
    }
    let mut out = b"LGB2".to_vec();
    out.push(kept);
    out.extend_from_slice(&stages);
    out.extend_from_slice(&pack[pos..]);
    out
}

fn counters(solver: &PcSolver) -> [u64; 4] {
    [
        solver.nodes,
        solver.legal_rejects,
        solver.placement_cache_hits,
        solver.placement_cache_misses,
    ]
}

#[test]
fn tall_solvers_share_legal_tables_without_stage7_restriction() {
    let pack = fs::read(pack_path()).unwrap();
    let tail = tail_pack(&pack);
    let mut donor4 = PcSolver::new(4);
    assert!(donor4.load_legal_pack(&pack));
    let mut tall_donor = PcSolver::new(5);
    assert!(tall_donor.load_legal_pack(&tail));
    assert_eq!(tall_donor.legal_count(7), 0);
    let stage8 = legal_stage(&pack, 8);
    let pairs = [
        [Piece::I, Piece::T],
        [Piece::J, Piece::L],
        [Piece::O, Piece::S],
        [Piece::T, Piece::Z],
    ];
    for height in [5u8, 6] {
        let shift = u32::from(height - 4) * 10;
        let floor = (1u64 << shift) - 1;
        let mut from4 = PcSolver::new(height);
        let mut from_tall = PcSolver::new(height);
        let mut tail_only = PcSolver::new(height);
        let mut bare = PcSolver::new(height);
        assert!(from4.share_legal_from(&donor4));
        assert!(from_tall.share_legal_from(&tall_donor));
        assert!(tail_only.load_legal_pack(&tail));
        assert_eq!(from4.legal_count(7), donor4.legal_count(7));
        assert_eq!(from4.stage8_oracle_entries(), 24_748 * 7);
        assert_eq!(from4.stage9_oracle_entries(), 100 * 7);
        assert_eq!(
            from_tall.legal_memory_bytes(),
            tail_only.legal_memory_bytes()
        );

        // Ten I pieces fill the four rows above the floor. On the 6-line
        // solver they pass 28-cell boards, which a stage-7 check would reject.
        let mut cases = vec![(floor, vec![Piece::I; 10], false)];
        for &board in stage8.iter().step_by(1237) {
            for queue in pairs {
                for hold in [false, true] {
                    cases.push(((board << shift) | floor, queue.to_vec(), hold));
                }
            }
        }
        for (board, queue, hold) in cases {
            let expected = (
                signatures(tail_only.enumerate_pc(board, &queue, hold)),
                tail_only.can_pc(board, &queue, hold),
            );
            assert_eq!(
                expected.0,
                signatures(bare.enumerate_pc(board, &queue, hold))
            );
            for solver in [&mut from4, &mut from_tall] {
                let actual = (
                    signatures(solver.enumerate_pc(board, &queue, hold)),
                    solver.can_pc(board, &queue, hold),
                );
                assert_eq!(
                    actual, expected,
                    "h={height} board={board:x} queue={queue:?} hold={hold}"
                );
            }
            assert_eq!(counters(&from4), counters(&tail_only), "h={height}");
            assert_eq!(counters(&from_tall), counters(&tail_only), "h={height}");
        }
        assert!(tail_only.can_pc(floor, &[Piece::I; 10], false));
        assert_eq!(from4.legal_rejects, 0);
    }
}

#[test]
fn shared_legal_tables_outlive_the_donor() {
    let pack = fs::read(pack_path()).unwrap();
    let mut receiver = PcSolver::new(5);
    let mut reference = PcSolver::new(5);
    assert!(reference.load_legal_pack(&pack));
    let floor = (1u64 << 10) - 1;
    let board = (legal_stage(&pack, 8)[0] << 10) | floor;
    let queue = [Piece::I, Piece::T];
    assert!(receiver.can_pc(floor, &[Piece::I; 10], false));
    assert!(receiver.placement_cache_entries() > 0);
    {
        let mut donor = PcSolver::new(4);
        assert!(donor.load_legal_pack(&pack));
        assert!(receiver.share_legal_from(&donor));
    }
    assert_eq!(receiver.placement_cache_entries(), 0);
    assert_eq!(receiver.stage8_oracle_entries(), 24_748 * 7);
    assert_eq!(
        receiver.legal_memory_bytes(),
        reference.legal_memory_bytes()
    );
    for hold in [false, true] {
        assert_eq!(
            signatures(receiver.enumerate_pc(board, &queue, hold)),
            signatures(reference.enumerate_pc(board, &queue, hold))
        );
    }
    // A donor without tables leaves the receiver's shared tables in place.
    assert!(!receiver.share_legal_from(&PcSolver::new(4)));
    assert_eq!(receiver.stage8_oracle_entries(), 24_748 * 7);
}
