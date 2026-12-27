use super::{Decision, Incumbent, Matrix, Node, ONE};

pub(super) fn greedy(
    node: &Node,
    rows: &Matrix,
    columns: &[Vec<usize>],
    costs: &[i64],
    best: &mut Incumbent,
) {
    let mut hits: Vec<_> = columns.iter().map(Vec::len).collect();
    let mut coverage = vec![0; node.active.len()];
    let mut remaining = coverage.len();
    let mut picked = Vec::new();
    let mut preferred: Vec<_> = (0..columns.len()).filter(|&j| costs[j] < 0).collect();
    preferred.sort_unstable_by_key(|&j| costs[j]);
    let mut preferred = preferred.into_iter();
    while remaining > 0 {
        let j = if let Some(j) = preferred.find(|&j| hits[j] >= 4) {
            j
        } else {
            if picked.len() + node.selected.len() > best.count + 5 {
                return;
            }
            (0..columns.len())
                .filter(|&j| hits[j] > 0)
                .min_by_key(|&j| costs[j] - 2 * ONE * hits[j] as i64)
                .unwrap()
        };
        picked.push(j);
        for &i in &columns[j] {
            coverage[i] += 1;
            if coverage[i] == 1 {
                remaining -= 1;
                for &id in rows.row(i) {
                    hits[id as usize] -= 1;
                }
            }
        }
    }
    picked.retain(|&j| {
        if columns[j].iter().any(|&i| coverage[i] == 1) {
            return true;
        }
        for &i in &columns[j] {
            coverage[i] -= 1;
        }
        false
    });
    if node.selected.len() + picked.len() < best.count {
        best.count = node.selected.len() + picked.len();
        best.selected.clone_from(&node.selected);
        best.selected.extend(picked.into_iter().map(|j| j as u32));
    }
}

pub(super) fn local_search(
    node: &Node,
    rows: &Matrix,
    columns: &[Vec<usize>],
    best: &mut Incumbent,
    steps: u32,
) {
    let mut cover = WeightedCover::new(rows, columns);
    for &id in &best.selected {
        if node.decisions[id as usize] == Decision::Free {
            cover.flip(id as usize);
        }
    }
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut last = usize::MAX;
    for step in 1..=steps {
        while cover.uncovered.is_empty() {
            if node.selected.len() + cover.size < best.count {
                best.count = node.selected.len() + cover.size;
                best.selected.clone_from(&node.selected);
                best.selected.extend(
                    (0..columns.len())
                        .filter(|&j| cover.chosen[j])
                        .map(|j| j as u32),
                );
            }
            let drop = cover.cheapest(usize::MAX).unwrap();
            cover.flip(drop);
        }
        let Some(drop) = cover.cheapest(last) else {
            break;
        };
        cover.flip(drop);
        cover.changed[drop] = step;
        cover.allowed[drop] = false;

        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let i = cover.uncovered[(rng % cover.uncovered.len() as u64) as usize];
        let row = rows.row(i);
        let add = row
            .iter()
            .map(|&id| id as usize)
            .filter(|&j| cover.allowed[j])
            .max_by_key(|&j| (cover.score[j], u32::MAX - cover.changed[j]))
            .unwrap_or(row[0] as usize);
        cover.flip(add);
        cover.changed[add] = step;
        last = add;
        for &i in &cover.uncovered {
            cover.weight[i] += 1;
            for &id in rows.row(i) {
                cover.score[id as usize] += 1;
            }
        }
    }
}

struct WeightedCover<'a> {
    rows: &'a Matrix,
    columns: &'a [Vec<usize>],
    chosen: Vec<bool>,
    size: usize,
    coverage: Vec<u32>,
    uncovered: Vec<usize>,
    position: Vec<usize>,
    weight: Vec<i64>,
    // Weight gained by adding an absent column or lost by removing a present one.
    score: Vec<i64>,
    allowed: Vec<bool>,
    changed: Vec<u32>,
}

impl<'a> WeightedCover<'a> {
    fn new(rows: &'a Matrix, columns: &'a [Vec<usize>]) -> Self {
        let count = rows.offsets.len() - 1;
        Self {
            rows,
            columns,
            chosen: vec![false; columns.len()],
            size: 0,
            coverage: vec![0; count],
            uncovered: (0..count).collect(),
            position: (0..count).collect(),
            weight: vec![1; count],
            score: columns.iter().map(|column| column.len() as i64).collect(),
            allowed: vec![true; columns.len()],
            changed: vec![0; columns.len()],
        }
    }

    fn cheapest(&self, except: usize) -> Option<usize> {
        (0..self.columns.len())
            .filter(|&j| self.chosen[j] && j != except)
            .min_by_key(|&j| (self.score[j], self.changed[j]))
    }

    fn flip(&mut self, j: usize) {
        let add = !self.chosen[j];
        self.chosen[j] = add;
        if add {
            self.size += 1;
        } else {
            self.size -= 1;
        }
        for &i in &self.columns[j] {
            let weight = self.weight[i];
            let row = self.rows.row(i);
            if add {
                self.coverage[i] += 1;
                if self.coverage[i] == 1 {
                    let pos = self.position[i];
                    self.uncovered.swap_remove(pos);
                    if pos < self.uncovered.len() {
                        self.position[self.uncovered[pos]] = pos;
                    }
                }
            } else {
                self.coverage[i] -= 1;
                if self.coverage[i] == 0 {
                    self.position[i] = self.uncovered.len();
                    self.uncovered.push(i);
                }
            }
            let others = self.coverage[i] - u32::from(add);
            if others <= 1 {
                for &id in row {
                    let k = id as usize;
                    if others == 0 {
                        self.allowed[k] = true;
                    }
                    if k != j && (others == 0 || self.chosen[k]) {
                        self.score[k] += if add { -weight } else { weight };
                    }
                }
            }
        }
    }
}
