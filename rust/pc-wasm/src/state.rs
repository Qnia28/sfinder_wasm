use pc_core::{PcSolver, Solution};

pub struct WasmSolver {
    pub(crate) core: PcSolver,
    pub(crate) solutions: Vec<Solution>,
    pub(crate) solution_saves: Vec<u8>,
    pub(crate) pattern_offsets: Vec<u32>,
    pub(crate) pattern_case_ids: Vec<u32>,
    pub(crate) pattern_order_counts: Vec<u32>,
    pub(crate) path_coverage_counts: Vec<u32>,
    pub(crate) save_outcome_words: Vec<u32>,
    pub(crate) cover_selected: Vec<u32>,
    pub(crate) cover_quality: Vec<u32>,
    #[cfg(feature = "research")]
    pub(crate) cover_proven_prefix: Vec<u32>,
    pub(crate) cover_searched_states: u64,
    pub(crate) cover_lower_bound: u32,
    pub(crate) cover_kernel_offsets: Vec<u32>,
    pub(crate) cover_kernel_ids: Vec<u32>,
    pub(crate) cover_kernel_solution_ids: Vec<u32>,
    pub(crate) cover_kernel_forced: Vec<u32>,
}

impl WasmSolver {
    pub(crate) fn new(height: u8) -> Self {
        Self {
            core: PcSolver::new(height),
            solutions: Vec::new(),
            solution_saves: Vec::new(),
            pattern_offsets: Vec::new(),
            pattern_case_ids: Vec::new(),
            pattern_order_counts: Vec::new(),
            path_coverage_counts: Vec::new(),
            save_outcome_words: Vec::new(),
            cover_selected: Vec::new(),
            cover_quality: Vec::new(),
            #[cfg(feature = "research")]
            cover_proven_prefix: Vec::new(),
            cover_searched_states: 0,
            cover_lower_bound: 0,
            cover_kernel_offsets: Vec::new(),
            cover_kernel_ids: Vec::new(),
            cover_kernel_solution_ids: Vec::new(),
            cover_kernel_forced: Vec::new(),
        }
    }
}
