//! Exact per-geometry successful suffix languages for preferred-solution queries.
//! Original row mapping is part of the state; no colored geometry is merged.
use crate::{
    FastMap, board_mask,
    dag::{
        CompactSolution, FlatDag, TERMINAL_LAST_PIECE_BASE, TERMINAL_NODE, covered_cells,
        full_row_mask, is_split, is_terminal_node, map_placement_to_original,
    },
    order_language::OrderLanguage,
};
use std::rc::Rc;
// The language ID becomes its distinct order count at the root.
type Rows = FastMap<CompactSolution, (u32, u8)>;
pub(crate) fn collect(
    height: u8,
    dag: &FlatDag,
    root: u32,
    initial: u64,
    budget: usize,
) -> Option<(Rows, usize)> {
    struct Builder<'a> {
        height: u8,
        counted: u64,
        dag: &'a FlatDag,
        language: OrderLanguage,
        memo: FastMap<(u32, u8), Rc<Rows>>,
        entries: usize,
        budget: usize,
    }
    impl Builder<'_> {
        fn merge(
            &mut self,
            rows: &mut Rows,
            color: CompactSolution,
            word: u32,
            cost: u8,
        ) -> Option<()> {
            let (language, best) = rows.entry(color).or_insert((0, 15));
            *language = self.language.union(*language, word)?;
            *best = (*best).min(cost);
            Some(())
        }

        fn visit(&mut self, node: u32, cleared: u8, occupied: u64) -> Option<Rc<Rows>> {
            // The node's board and cleared row mapping determine occupied.
            if let Some(rows) = self.memo.get(&(node, cleared)) {
                return Some(Rc::clone(rows));
            }
            if self.memo.len() >= self.budget || self.entries >= 500_000 {
                return None;
            }
            let mut rows = Rows::default();
            for edge in self.dag.edges(node) {
                if edge.next >= TERMINAL_LAST_PIECE_BASE {
                    // BestLanguage reconstructs bottom-up and requires single-step TERMINAL_NODE leaves.
                    if edge.next != TERMINAL_NODE {
                        return None;
                    }
                } else if self.dag.productive[edge.next as usize] != 2 {
                    continue;
                }
                let piece = edge.piece();
                let Some((next_cleared, mask)) = map_placement_to_original(
                    self.height,
                    cleared,
                    piece,
                    edge.orientation(),
                    edge.x(),
                    edge.y(),
                    edge.raw_full_rows(),
                ) else {
                    continue;
                };
                let split = is_split(cleared, mask) as u8;
                if edge.next == TERMINAL_NODE {
                    let color = CompactSolution::default().with_piece_mask(piece, mask);
                    let word = self.language.prepend(piece as usize, 1)?;
                    self.merge(&mut rows, color, word, split)?;
                } else {
                    let next = occupied | mask;
                    let cost =
                        split + covered_cells(next, next_cleared, self.counted).count_ones() as u8;
                    let suffix = self.visit(edge.next, next_cleared, next)?;
                    for (&color, &(language, remaining)) in suffix.iter() {
                        let color = color.with_piece_mask(piece, mask);
                        let word = self.language.prepend(piece as usize, language)?;
                        self.merge(&mut rows, color, word, cost + remaining)?;
                    }
                }
                if self.entries + rows.len() > 500_000 {
                    return None;
                }
            }
            self.entries += rows.len();
            let rows = Rc::new(rows);
            self.memo.insert((node, cleared), Rc::clone(&rows));
            Some(rows)
        }
    }
    if budget == 0 || is_terminal_node(root) || (root as usize) >= dag.productive.len() {
        return None;
    }
    let full = board_mask(height);
    let initial = initial & full;
    let cleared = full_row_mask(initial, height);
    let mut builder = Builder {
        height,
        counted: full & !covered_cells(initial, cleared, full),
        dag,
        language: OrderLanguage::new(budget),
        memo: FastMap::default(),
        entries: 0,
        budget,
    };
    let rows = builder.visit(root, cleared, initial)?;
    let counts = builder.language.counts();
    Some((
        rows.iter()
            .map(|(&color, &(id, cost))| {
                (
                    color,
                    (counts[id as usize].min(u32::MAX as u64) as u32, cost),
                )
            })
            .collect(),
        builder.language.children.len(),
    ))
}
