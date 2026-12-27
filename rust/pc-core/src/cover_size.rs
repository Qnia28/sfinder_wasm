use super::bitmatrix::minimal_row_indices_u32;
use super::{BoundedCoverResult, CoverResult};

#[path = "cover_size_heuristics.rs"]
mod heuristics;

// Prices are clamped to [0, 1]. Even summing one price per CSR entry
// (u32 offsets) takes at most 56 bits, including negative reduced costs.
const ONE: i64 = 1 << 24;
const CORE_ROWS: usize = 120;

pub fn solve_cover_size(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
) -> Option<CoverResult> {
    match solve_cover_size_bounded(raw_cases, solution_count, None)? {
        BoundedCoverResult::Proven(result) => Some(result),
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}

pub fn solve_cover_size_bounded(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    state_budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    let rows = size_rows(raw_cases, solution_count)?;
    let active = minimal_row_indices_u32(&rows, solution_count);
    search(&rows, active, solution_count, state_budget)
}

pub fn solve_cover_size_best_effort(
    raw_cases: &[Vec<(u32, u32)>],
    solution_count: usize,
    state_budget: Option<u64>,
) -> Option<(CoverResult, usize)> {
    let rows = size_rows(raw_cases, solution_count)?;
    let active = minimal_row_indices_u32(&rows, solution_count);
    let outcome = run_search(&rows, active, solution_count, state_budget, true)?;
    Some((outcome.result, outcome.lower_bound))
}

fn size_rows(raw_cases: &[Vec<(u32, u32)>], solution_count: usize) -> Option<Vec<Vec<u32>>> {
    let mut rows = Vec::with_capacity(raw_cases.len());
    for case in raw_cases {
        let mut ids: Vec<_> = case.iter().map(|&(id, _)| id).collect();
        ids.sort_unstable();
        ids.dedup();
        if *ids.last()? as usize >= solution_count {
            return None;
        }
        rows.push(ids);
    }
    Some(rows)
}

pub(super) fn search(
    rows: &[Vec<u32>],
    active: Vec<usize>,
    columns: usize,
    budget: Option<u64>,
) -> Option<BoundedCoverResult> {
    let outcome = run_search(rows, active, columns, budget, false)?;
    Some(if outcome.complete {
        BoundedCoverResult::Proven(outcome.result)
    } else {
        BoundedCoverResult::BudgetExceeded(outcome.result)
    })
}

struct SizeOutcome {
    result: CoverResult,
    complete: bool,
    lower_bound: usize,
}

fn run_search(
    rows: &[Vec<u32>],
    active: Vec<usize>,
    columns: usize,
    budget: Option<u64>,
    best_effort: bool,
) -> Option<SizeOutcome> {
    let mut result = CoverResult {
        selected: Vec::new(),
        quality: Vec::new(),
        searched_states: 0,
    };
    if rows.is_empty() {
        return Some(SizeOutcome {
            result,
            complete: true,
            lower_bound: 0,
        });
    }
    let mut incidence = vec![Vec::new(); columns];
    for &i in &active {
        for &id in &rows[i] {
            incidence[id as usize].push(i);
        }
    }
    let entries = incidence.iter().map(Vec::len).sum::<usize>();
    let mut search = Search {
        rows,
        dual: Dual::new(columns),
        best: Incumbent {
            count: columns + 1,
            selected: Vec::new(),
        },
        nodes: 0,
        finished: 0.0,
        budget,
        // Scale the initial work by incidence count, not elapsed time.
        first_check: (3_000_000 / entries).clamp(1, 200) as u64,
        root_iterations: if best_effort {
            (10_000_000_000u64 / entries as u64).clamp(100, 2000) as usize
        } else {
            (30_000_000 / entries).clamp(1, 2000)
        },
        local_steps: if best_effort { 10_000 } else { 1_000 },
        root_lower_bound: 0,
    };
    let complete = search.visit(Node::root(rows, active, &incidence), 1.0);
    result.searched_states = search.nodes;
    if complete || best_effort {
        result.selected = search.best.validate(rows, columns)?;
    }
    // Root fixings preserve only covers strictly smaller than the incumbent.
    let lower_bound = if complete {
        result.selected.len()
    } else {
        search.root_lower_bound.min(result.selected.len())
    };
    Some(SizeOutcome {
        result,
        complete,
        lower_bound,
    })
}

struct Incumbent {
    count: usize,
    selected: Vec<u32>,
}

impl Incumbent {
    fn validate(mut self, rows: &[Vec<u32>], columns: usize) -> Option<Vec<u32>> {
        self.selected.sort_unstable();
        self.selected.dedup();
        if self.selected.len() != self.count {
            return None;
        }
        let mut chosen = vec![false; columns];
        for &id in &self.selected {
            chosen[id as usize] = true;
        }
        rows.iter()
            .all(|row| row.iter().any(|&id| chosen[id as usize]))
            .then_some(self.selected)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Decision {
    Free,
    Excluded,
    Selected,
}

#[derive(Clone)]
struct Node<'a> {
    incidence: &'a [Vec<usize>],
    // -1 is covered; 0 is uncovered and infeasible.
    remaining: Vec<i32>,
    active: Vec<usize>,
    prices: Vec<i64>,
    decisions: Vec<Decision>,
    selected: Vec<u32>,
}

impl<'a> Node<'a> {
    fn root(rows: &[Vec<u32>], active: Vec<usize>, incidence: &'a [Vec<usize>]) -> Self {
        let prices = active
            .iter()
            .map(|&i| {
                let degree = rows[i]
                    .iter()
                    .map(|&id| incidence[id as usize].len() as i64)
                    .max()
                    .unwrap();
                (ONE + degree / 2) / degree
            })
            .collect();
        Self {
            incidence,
            remaining: rows.iter().map(|row| row.len() as i32).collect(),
            active,
            prices,
            decisions: vec![Decision::Free; incidence.len()],
            selected: Vec::new(),
        }
    }

    fn select(&mut self, id: u32) {
        self.decisions[id as usize] = Decision::Selected;
        self.selected.push(id);
        for &i in &self.incidence[id as usize] {
            self.remaining[i] = -1;
        }
    }

    fn exclude(&mut self, id: u32) {
        self.decisions[id as usize] = Decision::Excluded;
        for &i in &self.incidence[id as usize] {
            if self.remaining[i] > 0 {
                self.remaining[i] -= 1;
            }
        }
    }

    fn target(&self, best: &Incumbent) -> i64 {
        (best.count as i64 - 1 - self.selected.len() as i64) * ONE
    }

    fn compact(&mut self, rows: &[Vec<u32>], best: &Incumbent) -> Option<()> {
        for pos in 0..self.active.len() {
            let i = self.active[pos];
            match self.remaining[i] {
                0 => return None,
                1 => {
                    let &id = rows[i]
                        .iter()
                        .find(|&&id| self.decisions[id as usize] == Decision::Free)?;
                    self.select(id);
                }
                _ => (),
            }
        }
        let mut kept = 0;
        for pos in 0..self.active.len() {
            let i = self.active[pos];
            if self.remaining[i] > 0 {
                self.active[kept] = i;
                self.prices[kept] = self.prices[pos];
                kept += 1;
            }
        }
        self.active.truncate(kept);
        self.prices.truncate(kept);
        (self.selected.len() < best.count).then_some(())
    }
}

// Only the current node needs a compact matrix. Ancestors retain row indices,
// prices and decisions, not the candidate lists or their transpose.
#[derive(Default)]
struct Matrix {
    offsets: Vec<usize>,
    ids: Vec<u32>,
}

impl Matrix {
    fn row(&self, i: usize) -> &[u32] {
        &self.ids[self.offsets[i]..self.offsets[i + 1]]
    }
}

struct Search<'a> {
    rows: &'a [Vec<u32>],
    dual: Dual,
    best: Incumbent,
    nodes: u64,
    finished: f64,
    budget: Option<u64>,
    first_check: u64,
    root_iterations: usize,
    local_steps: u32,
    root_lower_bound: usize,
}

struct Branch {
    id: u32,
    bound: i64,
    weight: f64,
}

impl Search<'_> {
    fn visit(&mut self, node: Node, weight: f64) -> bool {
        if let Some(limit) = self.budget {
            let estimate_limit = if self.nodes < 1000 {
                10_000_000.0
            } else {
                300_000.0
            };
            if self.nodes >= limit
                || (self.nodes >= self.first_check
                    && self.nodes as f64 > estimate_limit * self.finished)
            {
                return false;
            }
        }
        self.nodes += 1;
        let finished = self.finished + weight;
        if !self.explore(node, weight) {
            return false;
        }
        self.finished = finished;
        true
    }

    fn explore(&mut self, mut node: Node, weight: f64) -> bool {
        let root = self.nodes == 1;
        let Some(bound) = self.bound(&mut node, root) else {
            return true;
        };
        if node.active.is_empty() {
            self.best.count = node.selected.len();
            self.best.selected = node.selected;
            return true;
        }
        if root {
            heuristics::local_search(
                &node,
                &self.dual.rows,
                &self.dual.columns,
                &mut self.best,
                self.local_steps,
            );
        }
        let target = node.target(&self.best);
        if target <= 0 || bound > target {
            return true;
        }
        let branches = self.branches(&node, bound, target);
        let total: f64 = branches.iter().map(|b| b.weight).sum();
        for branch in branches {
            if branch.bound <= node.target(&self.best) {
                let mut child = node.clone();
                child.select(branch.id);
                if !self.visit(child, weight * branch.weight / total) {
                    return false;
                }
            }
            node.exclude(branch.id);
        }
        true
    }

    fn branches(&self, node: &Node, bound: i64, target: i64) -> Vec<Branch> {
        let &row = node
            .active
            .iter()
            .min_by_key(|&&i| node.remaining[i])
            .unwrap();
        let mut ids: Vec<_> = self.rows[row]
            .iter()
            .copied()
            .filter(|&id| node.decisions[id as usize] == Decision::Free)
            .collect();
        let dual = &self.dual;
        // Reduced cost minus 0.01 times the fraction of relaxed covers using it.
        ids.sort_unstable_by_key(|&id| {
            let j = id as usize;
            dual.best_costs[j] as i128 * 100 * dual.iterations as i128
                - (ONE * dual.frequency[j]) as i128
        });
        let mut base = bound;
        let mut branches = Vec::with_capacity(ids.len());
        for id in ids {
            let cost = dual.best_costs[id as usize];
            let child_bound = base + cost.max(0);
            let weight = if child_bound <= target {
                ((bound - child_bound) as f64 * (2.5 / ONE as f64)).exp()
            } else {
                0.0
            };
            branches.push(Branch {
                id,
                bound: child_bound,
                weight,
            });
            // Later siblings must pay for excluding this candidate.
            base += (-cost).max(0);
        }
        branches
    }

    fn bound(&mut self, node: &mut Node, root: bool) -> Option<i64> {
        let dual = &mut self.dual;
        node.compact(self.rows, &self.best)?;
        if node.active.is_empty() {
            return Some(0);
        }
        dual.load(node, self.rows, root);
        dual.frequency.fill(0);
        let mut factor = if root { 1.0 } else { 0.5 };
        let mut stalled = 0;
        let limit = if root { self.root_iterations } else { 100 };
        for iteration in 1..=limit {
            dual.iterations = iteration as i64;
            let lower = dual.evaluate();
            if root {
                let bound = node.selected.len() + ((lower.max(0) + ONE - 1) / ONE) as usize;
                self.root_lower_bound = self.root_lower_bound.max(bound);
            }
            if lower > node.target(&self.best) {
                return None;
            }
            if lower > dual.best + ONE / 500 {
                stalled = 0;
            } else {
                stalled += 1;
            }
            if lower > dual.best {
                dual.best = lower;
                dual.best_prices.copy_from_slice(&dual.prices);
                dual.best_costs.copy_from_slice(&dual.costs);
            }
            if !root && iteration >= 20 && dual.best < node.target(&self.best) - ONE {
                break;
            }
            if root && (iteration == 1 || iteration > 30 && iteration % 5 == 0) {
                heuristics::greedy(node, &dual.rows, &dual.columns, &dual.costs, &mut self.best);
            }
            let gap = node.target(&self.best) - lower;
            if gap < 0 {
                return None;
            }
            if dual.fix(node, gap) {
                dual.store(node);
                node.compact(self.rows, &self.best)?;
                if node.active.is_empty() {
                    return Some(0);
                }
                dual.load(node, self.rows, root);
                continue;
            }
            if stalled >= 20 {
                factor *= 0.7;
                stalled = 0;
                dual.prices.copy_from_slice(&dual.best_prices);
                if factor < 0.005 {
                    break;
                }
            }
            if !dual.update_prices(factor, gap) {
                break;
            }
        }
        dual.store(node);
        // Give rows missed by the average relaxed cover a chance to enter the next core.
        for (i, price) in node.prices.iter_mut().enumerate() {
            if *price == 0 {
                let hits: i64 = self.rows[node.active[i]]
                    .iter()
                    .filter(|&&id| node.decisions[id as usize] == Decision::Free)
                    .map(|&id| dual.frequency[id as usize])
                    .sum();
                if hits < dual.iterations {
                    *price = ONE * (dual.iterations - hits) / (20 * dual.iterations);
                }
            }
        }
        Some(dual.best)
    }
}

struct Dual {
    core: Vec<usize>,
    rows: Matrix,
    columns: Vec<Vec<usize>>,
    prices: Vec<i64>,
    costs: Vec<i64>,
    best: i64,
    best_prices: Vec<i64>,
    best_costs: Vec<i64>,
    frequency: Vec<i64>,
    iterations: i64,
    gradient: Vec<i32>,
    direction: Vec<f32>,
}

impl Dual {
    fn new(columns: usize) -> Self {
        Self {
            core: Vec::new(),
            rows: Matrix::default(),
            columns: vec![Vec::new(); columns],
            prices: Vec::new(),
            costs: vec![0; columns],
            best: 0,
            best_prices: Vec::new(),
            best_costs: vec![0; columns],
            frequency: vec![0; columns],
            iterations: 0,
            gradient: Vec::new(),
            direction: Vec::new(),
        }
    }

    fn load(&mut self, node: &Node, rows: &[Vec<u32>], root: bool) {
        self.core.clear();
        self.core.extend(0..node.active.len());
        if !root && self.core.len() > CORE_ROWS {
            self.core
                .select_nth_unstable_by_key(CORE_ROWS, |&i| -node.prices[i]);
            self.core.truncate(CORE_ROWS);
        }
        for column in &mut self.columns {
            column.clear();
        }
        self.prices.clear();
        self.rows.offsets.clear();
        self.rows.offsets.push(0);
        self.rows.ids.clear();
        for (r, &i) in self.core.iter().enumerate() {
            self.prices.push(node.prices[i]);
            for &id in &rows[node.active[i]] {
                if node.decisions[id as usize] == Decision::Free {
                    self.rows.ids.push(id);
                    self.columns[id as usize].push(r);
                }
            }
            self.rows.offsets.push(self.rows.ids.len());
        }
        self.gradient.resize(self.core.len(), 0);
        self.direction.clear();
        self.direction.resize(self.core.len(), 0.0);
        self.best_prices.clone_from(&self.prices);
        self.best = i64::MIN;
    }

    fn store(&mut self, node: &mut Node) {
        if self.best == i64::MIN {
            // A fixing on the last iteration invalidates the previous bound.
            self.best = 0;
            self.best_costs.fill(0);
        }
        node.prices.fill(0);
        for (&i, &price) in self.core.iter().zip(&self.best_prices) {
            node.prices[i] = price;
        }
    }

    // Relax row constraints at nonnegative prices. Minimizing over independent
    // binary columns gives sum(prices) + sum(min(0, reduced_cost)).
    fn evaluate(&mut self) -> i64 {
        self.costs.fill(ONE);
        let mut lower = 0;
        for (i, &price) in self.prices.iter().enumerate() {
            if price > 0 {
                lower += price;
                for &id in self.rows.row(i) {
                    self.costs[id as usize] -= price;
                }
            }
        }
        self.gradient.fill(1);
        for (j, &cost) in self.costs.iter().enumerate() {
            if cost < 0 {
                lower += cost;
                self.frequency[j] += 1;
                for &r in &self.columns[j] {
                    self.gradient[r] -= 1;
                }
            }
        }
        lower
    }

    fn fix(&self, node: &mut Node, gap: i64) -> bool {
        // Reversing the relaxed choice costs |cost|. Equality can still improve K.
        let mut changed = false;
        for (j, &cost) in self.costs.iter().enumerate() {
            if cost.abs() > gap && !self.columns[j].is_empty() {
                if cost > 0 {
                    node.exclude(j as u32);
                } else {
                    node.select(j as u32);
                }
                changed = true;
            }
        }
        changed
    }

    fn update_prices(&mut self, factor: f32, gap: i64) -> bool {
        let mut norm = 0.0;
        for ((&price, &gradient), direction) in self
            .prices
            .iter()
            .zip(&self.gradient)
            .zip(&mut self.direction)
        {
            let floor = if price == 0 { 0.0 } else { f32::MIN };
            *direction = ((gradient as f32).max(floor) + 0.9 * *direction).max(floor);
            norm += *direction * *direction;
        }
        if norm == 0.0 {
            return false;
        }
        let step = factor * (gap + ONE / 2) as f32 / norm;
        for (price, &direction) in self.prices.iter_mut().zip(&self.direction) {
            *price = ((*price as f32 + step * direction + 0.5) as i64).clamp(0, ONE);
        }
        true
    }
}
