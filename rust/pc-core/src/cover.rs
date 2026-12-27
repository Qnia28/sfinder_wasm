#[cfg(test)]
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoverResult {
    pub selected: Vec<u32>,
    pub quality: Vec<u32>,
    pub searched_states: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoundedCoverResult {
    Proven(CoverResult),
    BudgetExceeded(CoverResult),
}

#[path = "cover_kernel.rs"]
mod kernel;
pub use kernel::{CoverKernel, cover_kernel, cover_kernel_csr};

#[path = "cover_refine.rs"]
mod refine;
pub use refine::refine_cover_quality_csr;

#[path = "cover_bitmatrix.rs"]
mod bitmatrix;

#[path = "cover_size.rs"]
mod size;
pub use size::{solve_cover_size, solve_cover_size_best_effort, solve_cover_size_bounded};

#[path = "cover_integrated.rs"]
mod integrated;
pub use integrated::{
    solve_cover_optimal, solve_quality_integrated_bounded,
    solve_quality_integrated_dominance_bounded, solve_quality_integrated_partitioned_bounded,
};

#[path = "cover_threshold_model.rs"]
mod threshold_model;

#[path = "cover_threshold.rs"]
mod threshold;
pub use threshold::{
    solve_quality_threshold_bounded, solve_quality_threshold_bounded_with_options,
    solve_quality_threshold_progress_bounded, solve_quality_threshold_with_locked_prefix,
};

#[cfg(test)]
use bitmatrix::normalize_quality_cases;
#[cfg(test)]
use integrated::{
    QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS, QualityHistogramState, quality_vector,
    solve_cover_optimal_with_histogram_switch, solve_quality_integrated,
    solve_quality_integrated_bounded_with_histogram_switch, solve_quality_integrated_with_options,
};
#[cfg(test)]
use threshold::{fixed_quality_internal, solve_quality_threshold};
#[cfg(test)]
use threshold_model::{
    QualityThresholdData, QualityThresholdState, THRESHOLD_DATA_BUILDS, compress_weighted_rows,
    full_base_coverage, threshold_count_for_selected, threshold_static_active_candidates,
    top_available_gain_sum_and_max, try_compute_cover_dominators,
};

#[cfg(test)]
#[path = "cover_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cover_threshold_tests.rs"]
mod cover_threshold_tests;
