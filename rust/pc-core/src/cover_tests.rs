use super::*;

#[test]
fn bounded_threshold_prefix_matches_independent_oracle() {
    let mut state = 441u32;
    let mut next = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state
    };
    let mut partial_prefixes = 0;
    for sample in 0..100 {
        let n = 3 + (next() % 5) as usize;
        let mut cases = Vec::new();
        for _ in 0..(3 + next() % 7) {
            let mut row = Vec::new();
            for id in 0..n as u32 {
                if next() % 3 != 0 {
                    row.push((id, if sample % 5 == 0 { 1 } else { 1 + next() % 6 }));
                }
            }
            if row.is_empty() {
                row.push((next() % n as u32, 1));
            }
            cases.push(row);
        }
        if sample % 3 == 0 {
            cases.push(cases[0].clone());
        }
        if sample % 4 == 0 {
            let (id, q) = cases[0][0];
            cases[0].push((id, q.saturating_sub(1).max(1)));
        }
        let (oracle, seed) = brute_partition_oracle(&cases, n);
        let normalized = normalize_quality_cases(&cases, n).unwrap();
        let mut levels: Vec<u32> = normalized
            .iter()
            .flat_map(|r| r.iter().map(|&(_, q)| q))
            .collect();
        levels.sort_unstable();
        levels.dedup();
        if levels.len() > 1 {
            levels.remove(0);
        }
        for budget in [Some(0), Some(1), Some(3), Some(10), Some(30), None] {
            let plain =
                solve_quality_threshold_bounded(&cases, n, oracle.selected.len(), &seed, budget)
                    .unwrap();
            let (progress, prefix) = solve_quality_threshold_progress_bounded(
                &cases,
                n,
                oracle.selected.len(),
                &seed,
                budget,
            )
            .unwrap();
            assert_eq!(plain, progress);
            assert!(prefix.len() <= levels.len());
            let incumbent = match &progress {
                BoundedCoverResult::Proven(r) => {
                    assert_eq!(r.selected, oracle.selected);
                    assert_eq!(prefix.len(), levels.len());
                    r
                }
                BoundedCoverResult::BudgetExceeded(r) => {
                    if !prefix.is_empty() {
                        partial_prefixes += 1;
                    }
                    r
                }
            };
            for (index, &target) in prefix.iter().enumerate() {
                let count = |q: &[u32]| q.iter().filter(|&&v| v >= levels[index]).count() as u32;
                assert_eq!(target, count(&oracle.quality));
                assert_eq!(target, count(&incumbent.quality));
            }
        }
    }
    assert!(
        partial_prefixes > 0,
        "must exercise budget exits after a proved threshold"
    );
}

fn brute_partition_oracle(cases: &[Vec<(u32, u32)>], n: usize) -> (CoverResult, Vec<u32>) {
    let mut best: Option<CoverResult> = None;
    let mut seed = Vec::new();
    for mask in 0usize..(1usize << n) {
        let selected: Vec<u32> = (0..n)
            .filter(|&id| mask & (1 << id) != 0)
            .map(|id| id as u32)
            .collect();
        if cases
            .iter()
            .any(|row| !row.iter().any(|&(id, _)| mask & (1 << id) != 0))
        {
            continue;
        }
        let mut quality: Vec<u32> = cases
            .iter()
            .map(|row| {
                row.iter()
                    .filter(|&&(id, _)| mask & (1 << id) != 0)
                    .map(|&(_, q)| q)
                    .max()
                    .unwrap()
            })
            .collect();
        quality.sort_unstable();
        if best
            .as_ref()
            .is_none_or(|b| selected.len() <= b.selected.len())
        {
            seed = selected.clone();
        }
        if best.as_ref().is_none_or(|b| {
            selected.len() < b.selected.len()
                || (selected.len() == b.selected.len()
                    && (quality > b.quality || (quality == b.quality && selected < b.selected)))
        }) {
            best = Some(CoverResult {
                selected,
                quality,
                searched_states: 0,
            });
        }
    }
    (best.unwrap(), seed)
}

fn assert_optimal_threshold_witness(
    cases: &[Vec<(u32, u32)>],
    expected: &CoverResult,
    actual: &CoverResult,
    context: &str,
) {
    assert_eq!(actual.selected.len(), expected.selected.len(), "{context}");
    assert!(
        actual.selected.windows(2).all(|pair| pair[0] < pair[1]),
        "{context}"
    );
    let mut quality: Vec<_> = cases
        .iter()
        .map(|row| {
            row.iter()
                .filter_map(|&(id, q)| actual.selected.contains(&id).then_some(q))
                .max()
                .unwrap_or_else(|| panic!("{context}: uncovered row {row:?}"))
        })
        .collect();
    quality.sort_unstable();
    assert_eq!(actual.quality, quality, "{context}: witness quality");
    assert_eq!(
        actual.quality, expected.quality,
        "{context}: optimal quality"
    );
}

#[test]
fn any_tie_threshold_matches_multilevel_brute_force_and_is_deterministic() {
    let mut state = 0x61b0_2e9du32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let qualities = [0, 0, 3, 3, 7, 7, u32::MAX];
    for sample in 0..320 {
        let base_count = 4 + next() % 5;
        let with_tie = sample % 4 == 0;
        let solution_count = base_count as usize + usize::from(with_tie);
        let mut cases = vec![vec![(0, 0), (1, 3), (2, 7)]];
        for _ in 0..(3 + next() % 8) {
            let mut row: Vec<_> = (0..base_count)
                .filter_map(|id| {
                    if next() % 100 < 45 {
                        Some((id, qualities[next() as usize % qualities.len()]))
                    } else {
                        None
                    }
                })
                .collect();
            if row.is_empty() {
                row.push((next() % base_count, 3));
            }
            cases.push(row);
        }
        if with_tie {
            // Every minimum cover must choose exactly one of these interchangeable candidates.
            cases.push(vec![(0, 3)]);
            for row in &mut cases {
                if let Some(&(_, q)) = row.iter().find(|&&(id, _)| id == 0) {
                    row.push((base_count, q));
                }
            }
        }
        if sample % 3 == 0 {
            cases.push(cases[0].clone());
        }
        if sample % 5 == 0 {
            cases[0].push((1, 0));
        }

        let (expected, seed) = brute_partition_oracle(&cases, solution_count);
        let solve = || {
            solve_quality_threshold_bounded_with_options(
                &cases,
                solution_count,
                expected.selected.len(),
                &seed,
                None,
                true,
            )
        };
        let Some(BoundedCoverResult::Proven(actual)) = solve() else {
            panic!("sample {sample}: unbounded threshold search did not finish");
        };
        assert_optimal_threshold_witness(&cases, &expected, &actual, &format!("sample {sample}"));
        assert_eq!(
            solve(),
            Some(BoundedCoverResult::Proven(actual)),
            "sample {sample}"
        );
    }
}

#[test]
fn threshold_freezes_and_restores_satisfied_priors_during_branching() {
    let fixtures = [
        (
            "zero target at search start",
            4,
            0,
            vec![
                vec![(0, 0)],
                vec![(1, 0)],
                vec![(0, 0), (2, 2)],
                vec![(1, 0), (3, 3)],
            ],
        ),
        (
            "target met by root-forced candidate 0",
            4,
            3,
            vec![
                vec![(0, 2)],
                vec![(1, 1), (2, 1), (3, 1)],
                vec![(0, 2), (1, 3), (2, 3)],
                vec![(0, 2), (3, 1)],
            ],
        ),
        (
            "depth-three freeze while sibling branches compete",
            9,
            4,
            vec![
                vec![(0, 1)],
                vec![(1, 1)],
                vec![(2, 2), (3, 2)],
                vec![(4, 1), (5, 1), (6, 1)],
                vec![(7, 3), (8, 4)],
                // These rows distinguish candidates in static dominance while
                // the root-forced 0 already covers them during branching.
                vec![(0, 1), (2, 1)],
                vec![(0, 1), (3, 1)],
                vec![(0, 1), (4, 1)],
                vec![(0, 1), (5, 1)],
                vec![(0, 1), (6, 1)],
                vec![(0, 1), (7, 1)],
                vec![(0, 1), (8, 1)],
                // At level 4, candidates 4 and 5 tie on current and base
                // gains. Only 5 helps finish level 3; level 2 is already frozen.
                vec![(0, 2), (4, 4), (5, 4)],
                vec![(0, 2), (5, 3)],
            ],
        ),
    ];
    for (name, solution_count, first_target, cases) in fixtures {
        let (expected, seed) = brute_partition_oracle(&cases, solution_count);
        assert_eq!(
            threshold_count_for_selected(&cases, &expected.selected, 2, solution_count),
            first_target,
            "{name}"
        );
        for any_tie in [false, true] {
            let Some(BoundedCoverResult::Proven(actual)) = fixed_quality_internal(
                &cases,
                solution_count,
                expected.selected.len(),
                &seed,
                &[],
                None,
                None,
                any_tie,
            ) else {
                panic!("{name}: unbounded threshold search did not finish");
            };
            assert_optimal_threshold_witness(&cases, &expected, &actual, name);
            if !any_tie {
                assert_eq!(actual.selected, expected.selected, "{name}");
            }
        }
    }
}

#[test]
fn threshold_skips_perfect_middle_and_final_levels_without_stable_ties() {
    let cases = vec![vec![(0, 4), (1, 4), (2, 3), (3, 2), (4, 1)]; 2];
    let solve = |budget, any_tie| {
        solve_quality_threshold_bounded_with_options(&cases, 5, 1, &[1], budget, any_tie)
    };
    let seed = CoverResult {
        selected: vec![1],
        quality: vec![4, 4],
        searched_states: 0,
    };
    assert_eq!(
        solve(Some(0), true),
        Some(BoundedCoverResult::BudgetExceeded(seed.clone()))
    );
    assert_eq!(solve(Some(1), true), Some(BoundedCoverResult::Proven(seed)));

    let Some(BoundedCoverResult::Proven(stable)) = solve(None, false) else {
        panic!("unbounded stable threshold search did not finish");
    };
    assert_eq!(stable.selected, vec![0]);
    assert_eq!(stable.quality, vec![4, 4]);
    assert!(stable.searched_states > 0);
}

#[test]
fn partitioned_integrated_matches_independent_enumeration_and_valid_bounded_incumbents() {
    let mut state = 0x9357_ae21u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for sample in 0..160 {
        let n = 4 + next() as usize % 6;
        let mut rows = Vec::new();
        for _ in 0..(3 + next() % 10) {
            let mut row: Vec<_> = (0..n as u32)
                .filter_map(|id| {
                    if next() % 3 == 0 {
                        Some((id, [1, 1, 7, 23, u32::MAX][next() as usize % 5]))
                    } else {
                        None
                    }
                })
                .collect();
            if row.is_empty() {
                row.push((next() % n as u32, 1));
            }
            if sample % 3 == 0 {
                row.push(row[0]);
            }
            rows.push(row);
        }
        rows.push(rows[0].clone()); // Original row multiplicity affects quality.
        let (expected, seed) = brute_partition_oracle(&rows, n);
        let historical = solve_quality_integrated(&rows, n, seed.len(), &seed).unwrap();
        assert_eq!(historical.selected, expected.selected);
        assert_eq!(historical.quality, expected.quality);
        for histogram_after in [1, u64::MAX] {
            for budget in [Some(0), Some(1), Some(2), Some(5), Some(32), None] {
                let result = solve_quality_integrated_with_options(
                    &rows,
                    n,
                    seed.len(),
                    &seed,
                    budget,
                    histogram_after,
                    false,
                    true,
                )
                .unwrap();
                let (proven, value) = match result {
                    BoundedCoverResult::Proven(r) => (true, r),
                    BoundedCoverResult::BudgetExceeded(r) => (false, r),
                };
                assert_eq!(value.selected.len(), seed.len());
                assert!(value.selected.windows(2).all(|pair| pair[0] < pair[1]));
                let mut quality = Vec::new();
                for row in &rows {
                    quality.push(
                        row.iter()
                            .filter(|&&(id, _)| value.selected.contains(&id))
                            .map(|&(_, q)| q)
                            .max()
                            .expect("bounded incumbent must cover every original row"),
                    );
                }
                quality.sort_unstable();
                assert_eq!(value.quality, quality);
                assert!(value.quality >= quality_vector(&rows, &seed, n));
                if let Some(limit) = budget {
                    assert!(value.searched_states <= limit);
                }
                if proven {
                    assert_eq!(
                        value.selected, expected.selected,
                        "sample {sample}, budget {budget:?}"
                    );
                    assert_eq!(value.quality, expected.quality);
                } else {
                    assert!(budget.is_some());
                }
            }
        }
    }
}

#[test]
fn partition_excludes_only_earlier_siblings_and_reduces_duplicate_branches() {
    let triangle = vec![
        vec![(0, 1), (1, 1)],
        vec![(1, 1), (2, 1)],
        vec![(0, 1), (2, 1)],
    ];
    let historical = solve_quality_integrated(&triangle, 3, 2, &[1, 2]).unwrap();
    let BoundedCoverResult::Proven(partitioned) =
        solve_quality_integrated_partitioned_bounded(&triangle, 3, 2, &[1, 2], None).unwrap()
    else {
        panic!("unbounded must finish")
    };
    assert_eq!(partitioned.selected, vec![0, 1]);
    assert_eq!(partitioned.quality, historical.quality);
    assert!(partitioned.searched_states < historical.searched_states);

    // The best branch selects high ID 3 before low ID 0. A global ascending-ID
    // constraint would drop this cover. Local sibling exclusions must keep it.
    let rows = vec![
        vec![(3, 10), (4, 1)],
        vec![(0, 10), (1, 1)],
        vec![(1, 1), (3, 10)],
        vec![(2, 1), (3, 10)],
    ];
    let BoundedCoverResult::Proven(result) =
        solve_quality_integrated_partitioned_bounded(&rows, 5, 2, &[1, 3], None).unwrap()
    else {
        panic!("unbounded must finish")
    };
    assert_eq!(result.selected, vec![0, 3]);
    assert_eq!(result.quality, vec![10; 4]);
}

#[test]
fn optimal_cover_size_and_quality() {
    // A: X/Y, B: Z/W. X+Z has a bad second case; X+W is preferred.
    let cases = vec![vec![(0, 100), (1, 30)], vec![(2, 1), (3, 30)]];
    let result = solve_cover_optimal(&cases, 4).unwrap();
    assert_eq!(result.selected.len(), 2);
    assert_eq!(result.quality, vec![30, 100]);
    assert_eq!(result.selected, vec![0, 3]);
}

#[test]
fn fixed_size_quality_matches_optimal_cover() {
    let cases = vec![
        vec![(0, 9), (1, 5), (4, 7)],
        vec![(0, 2), (2, 8), (4, 4)],
        vec![(1, 7), (3, 8), (4, 6)],
        vec![(2, 5), (3, 9), (4, 3)],
    ];
    let optimal = solve_cover_optimal(&cases, 5).unwrap();
    let fixed =
        solve_quality_threshold(&cases, 5, optimal.selected.len(), &optimal.selected).unwrap();
    assert_eq!(fixed.selected, optimal.selected);
    assert_eq!(fixed.quality, optimal.quality);
}

#[test]
fn cover_kernel_preserves_minimum_size_on_random_small_matrices() {
    let mut state = 0x3141_5926u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    for sample in 0..120 {
        let solution_count = 2 + (next() as usize % 8);
        let case_count = 2 + (next() as usize % 9);
        let mut quality_cases = Vec::with_capacity(case_count);
        let mut size_cases = Vec::with_capacity(case_count);
        for _ in 0..case_count {
            let mut row = Vec::new();
            for solution in 0..solution_count {
                if next() % 100 < 45 {
                    row.push((solution as u32, 1 + next() % 10));
                }
            }
            if row.is_empty() {
                row.push(((next() as usize % solution_count) as u32, 1 + next() % 10));
            }
            size_cases.push(row.iter().map(|&(id, _)| id).collect());
            quality_cases.push(row);
        }
        let expected = solve_cover_size(&quality_cases, solution_count)
            .unwrap_or_else(|| panic!("original size failed on sample {sample}"));
        let kernel = cover_kernel(&size_cases, solution_count)
            .unwrap_or_else(|| panic!("kernelization failed on sample {sample}"));
        let residual: Vec<Vec<(u32, u32)>> = kernel
            .cases
            .iter()
            .map(|row| row.iter().map(|&id| (id, 0)).collect())
            .collect();
        let residual_k = solve_cover_size(&residual, kernel.solution_ids.len())
            .unwrap_or_else(|| panic!("residual size failed on sample {sample}"))
            .selected
            .len();
        assert_eq!(
            kernel.forced.len() + residual_k,
            expected.selected.len(),
            "K mismatch on sample {sample}"
        );
    }
}

// Greedy picks 0 and needs two more candidates. Only 1 and 2 cover every row in two.
#[test]
fn size_budget_requires_a_complete_proof() {
    let cases: Vec<_> = (0..6)
        .flat_map(|a| (a + 1..6).map(move |b| vec![(a, 1), (b, 1)]))
        .collect();
    let exact = solve_cover_size(&cases, 6).unwrap();
    assert_eq!(exact.selected.len(), 5);
    assert!(exact.searched_states > 1);
    for limit in [0, 1, exact.searched_states - 1] {
        assert_eq!(
            solve_cover_size_bounded(&cases, 6, Some(limit)),
            Some(BoundedCoverResult::BudgetExceeded(CoverResult {
                selected: vec![],
                quality: vec![],
                searched_states: limit,
            }))
        );
    }
    assert_eq!(
        solve_cover_size_bounded(&cases, 6, Some(exact.searched_states)),
        Some(BoundedCoverResult::Proven(exact))
    );
}

#[test]
fn best_effort_bounds_bracket_the_optimum() {
    let mut seed = 0x92de_35c1u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..120 {
        let n = 3 + next() % 9;
        let cases: Vec<Vec<_>> = (0..1 + next() % 32)
            .map(|_| (0..2 + next() % 3).map(|_| (next() % n, 0)).collect())
            .collect();
        let (exact, _) = brute_partition_oracle(&cases, n as usize);
        let k = exact.selected.len();
        for budget in [Some(1), Some(3), None] {
            let (answer, lower) = solve_cover_size_best_effort(&cases, n as usize, budget).unwrap();
            assert!(lower <= k && k <= answer.selected.len(), "{cases:?}");
            assert!(
                cases
                    .iter()
                    .all(|row| { row.iter().any(|(id, _)| answer.selected.contains(id)) })
            );
            if budget.is_none() {
                assert_eq!((lower, answer.selected.len()), (k, k));
            }
        }
    }
}

#[test]
fn best_effort_keeps_the_root_bound_across_fixing_and_branching() {
    // K5 needs four vertices. The star adds one: the initial dual gap is 1/2,
    // so fix excludes its three leaves (cost 2/3) and forces the center.
    let mut cases: Vec<_> = (0..5)
        .flat_map(|a| (a + 1..5).map(move |b| vec![(a, 0), (b, 0)]))
        .collect();
    cases.extend((6..9).map(|leaf| vec![(5, 0), (leaf, 0)]));
    for limit in [1, 2] {
        let (answer, lower) = solve_cover_size_best_effort(&cases, 9, Some(limit)).unwrap();
        assert_eq!(answer.searched_states, limit);
        assert!(answer.selected.contains(&5));
        assert_eq!((lower, answer.selected.len()), (4, 5));
    }
    let (answer, lower) = solve_cover_size_best_effort(&cases, 9, None).unwrap();
    assert_eq!((lower, answer.selected.len()), (5, 5));
}

#[test]
fn size_and_witness_match_brute_force_on_random_covers() {
    let mut seed = 0x92de_35c1u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..500 {
        let n = 3 + next() % 9;
        let cases: Vec<Vec<_>> = (0..1 + next() % 32)
            .map(|_| (0..2 + next() % (n / 2)).map(|_| (next() % n, 0)).collect())
            .collect();
        let (expected, _) = brute_partition_oracle(&cases, n as usize);
        let actual = solve_cover_size(&cases, n as usize).unwrap();
        assert_eq!(actual.selected.len(), expected.selected.len(), "{cases:?}");
        assert!(actual.selected.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            cases
                .iter()
                .all(|row| row.iter().any(|(id, _)| actual.selected.contains(id)))
        );
    }
}

#[test]
fn cover_size_matches_optimal_cover_on_random_small_matrices() {
    let mut state = 0x7a31_9d2bu32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    for _ in 0..100 {
        let solutions = 2 + (next() as usize % 7);
        let cases_len = 2 + (next() as usize % 8);
        let mut cases = Vec::with_capacity(cases_len);
        for _ in 0..cases_len {
            let mut row = Vec::new();
            for solution in 0..solutions {
                if next() % 100 < 45 {
                    row.push((solution as u32, 1 + next() % 10));
                }
            }
            if row.is_empty() {
                row.push(((next() as usize % solutions) as u32, 1 + next() % 10));
            }
            cases.push(row);
        }
        let expected = solve_cover_optimal(&cases, solutions).unwrap();
        let size = solve_cover_size(&cases, solutions).unwrap();
        assert_eq!(size.selected.len(), expected.selected.len());
        assert!(size.quality.is_empty());
    }
}

#[test]
fn redundant_case_does_not_change_cover_size() {
    let cases = vec![vec![(0, 1)], vec![(0, 1), (1, 10)], vec![(1, 10), (2, 10)]];
    let result = solve_cover_optimal(&cases, 3).unwrap();
    assert_eq!(result.selected.len(), 2);
    assert!(result.selected.contains(&0));
}

#[test]
fn locked_prefix_matches_full_fixed_count_search() {
    let cases = vec![
        vec![(0, 9), (1, 5), (4, 7)],
        vec![(0, 2), (2, 8), (4, 4)],
        vec![(1, 7), (3, 8), (4, 6)],
        vec![(2, 5), (3, 9), (4, 3)],
    ];
    let optimal = solve_cover_optimal(&cases, 5).unwrap();
    let full =
        solve_quality_threshold(&cases, 5, optimal.selected.len(), &optimal.selected).unwrap();
    let mut levels: Vec<u32> = cases
        .iter()
        .flat_map(|row| row.iter().map(|&(_, q)| q))
        .collect();
    levels.sort_unstable();
    levels.dedup();
    levels.remove(0);
    let first = threshold_count_for_selected(&cases, &full.selected, levels[0], 5);
    let locked = solve_quality_threshold_with_locked_prefix(
        &cases,
        5,
        full.selected.len(),
        &full.selected,
        &[first],
    )
    .unwrap();
    assert_eq!(locked.selected, full.selected);
    assert_eq!(locked.quality, full.quality);
}

#[test]
fn fixed_size_quality_matches_optimal_cover_on_random_small_matrices() {
    let mut state = 0x91e1_0da5u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    for sample in 0..120 {
        let solution_count = 4 + (next() as usize % 5);
        let case_count = 3 + (next() as usize % 7);
        let mut cases = Vec::with_capacity(case_count);
        for _ in 0..case_count {
            let mut row = Vec::new();
            for solution in 0..solution_count {
                if next() % 100 < 48 {
                    row.push((solution as u32, 1 + next() % 9));
                }
            }
            if row.is_empty() {
                row.push(((next() as usize % solution_count) as u32, 1 + next() % 9));
            }
            cases.push(row);
        }
        let Some(optimal) = solve_cover_optimal(&cases, solution_count) else {
            continue;
        };
        let fixed = solve_quality_threshold(
            &cases,
            solution_count,
            optimal.selected.len(),
            &optimal.selected,
        )
        .unwrap_or_else(|| panic!("fixed solver failed on sample {sample}"));
        assert_eq!(
            fixed.selected, optimal.selected,
            "selected mismatch on sample {sample}"
        );
        assert_eq!(
            fixed.quality, optimal.quality,
            "quality mismatch on sample {sample}"
        );
    }
}
#[test]
fn bounded_fixed_size_quality_proves_or_returns_valid_incumbent() {
    let cases = vec![
        vec![(0, 9), (1, 5), (4, 7)],
        vec![(0, 2), (2, 8), (4, 4)],
        vec![(1, 7), (3, 8), (4, 6)],
        vec![(2, 5), (3, 9), (4, 3)],
    ];
    let optimal = solve_cover_optimal(&cases, 5).unwrap();
    let expected = solve_quality_threshold_bounded(
        &cases,
        5,
        optimal.selected.len(),
        &optimal.selected,
        Some(1_000_000),
    )
    .unwrap();
    match expected {
        BoundedCoverResult::Proven(result) => {
            assert_eq!(result.selected, optimal.selected);
            assert_eq!(result.quality, optimal.quality);
        }
        BoundedCoverResult::BudgetExceeded(_) => {
            panic!("large budget unexpectedly exhausted")
        }
    }

    let bounded = solve_quality_threshold_bounded(
        &cases,
        5,
        optimal.selected.len(),
        &optimal.selected,
        Some(1),
    )
    .unwrap();
    match bounded {
        BoundedCoverResult::BudgetExceeded(result) => {
            assert_eq!(result.selected.len(), optimal.selected.len());
            let mut covered = vec![false; cases.len()];
            for (ci, row) in cases.iter().enumerate() {
                covered[ci] = row.iter().any(|(id, _)| result.selected.contains(id));
            }
            assert!(covered.into_iter().all(|x| x));
        }
        BoundedCoverResult::Proven(_) => panic!("budget=1 unexpectedly completed"),
    }
}

#[test]
fn integrated_fixed_size_matches_optimal_cover_on_random_small_matrices() {
    let mut state = 0x4f91_c2adu32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    for sample in 0..100 {
        let solution_count = 4 + (next() as usize % 5);
        let case_count = 3 + (next() as usize % 7);
        let mut cases = Vec::with_capacity(case_count);
        for _ in 0..case_count {
            let mut row = Vec::new();
            for solution in 0..solution_count {
                if next() % 100 < 48 {
                    row.push((solution as u32, 1 + next() % 9));
                }
            }
            if row.is_empty() {
                row.push(((next() as usize % solution_count) as u32, 1 + next() % 9));
            }
            cases.push(row);
        }
        let Some(optimal) = solve_cover_optimal(&cases, solution_count) else {
            continue;
        };
        let integrated = solve_quality_integrated(
            &cases,
            solution_count,
            optimal.selected.len(),
            &optimal.selected,
        )
        .unwrap_or_else(|| panic!("integrated fixed-K failed on sample {sample}"));
        assert_eq!(
            integrated.selected, optimal.selected,
            "selected mismatch on sample {sample}"
        );
        assert_eq!(
            integrated.quality, optimal.quality,
            "quality mismatch on sample {sample}"
        );
    }
}

#[test]
fn integrated_fixed_count_budget_returns_valid_incumbent() {
    let cases = vec![
        vec![(0, 9), (1, 5), (4, 7)],
        vec![(0, 2), (2, 8), (4, 4)],
        vec![(1, 7), (3, 8), (4, 6)],
        vec![(2, 5), (3, 9), (4, 3)],
    ];
    let optimal = solve_cover_optimal(&cases, 5).unwrap();
    let bounded = solve_quality_integrated_bounded(
        &cases,
        5,
        optimal.selected.len(),
        &optimal.selected,
        Some(1),
    )
    .unwrap();
    match bounded {
        BoundedCoverResult::BudgetExceeded(result) => {
            assert_eq!(result.selected.len(), optimal.selected.len());
            let chosen: HashSet<u32> = result.selected.iter().copied().collect();
            assert!(
                cases
                    .iter()
                    .all(|row| row.iter().any(|(id, _)| chosen.contains(id)))
            );
        }
        BoundedCoverResult::Proven(_) => panic!("budget=1 unexpectedly completed"),
    }
}

#[test]
fn integrated_dominance_matches_integrated_on_random_small_matrices() {
    let mut state = 0x9a31_74d2u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    for sample in 0..160 {
        let solution_count = 4 + (next() as usize % 5);
        let case_count = 3 + (next() as usize % 7);
        let mut cases = Vec::with_capacity(case_count);
        for _ in 0..case_count {
            let mut row = Vec::new();
            for solution in 0..solution_count {
                if next() % 100 < 52 {
                    // Include zero and duplicate quality values so membership
                    // remains independent from quality during dominance.
                    row.push((solution as u32, next() % 8));
                }
            }
            if row.is_empty() {
                row.push(((next() as usize % solution_count) as u32, next() % 8));
            }
            cases.push(row);
        }
        let Some(optimal) = solve_cover_optimal(&cases, solution_count) else {
            continue;
        };
        let historical = solve_quality_integrated_bounded(
            &cases,
            solution_count,
            optimal.selected.len(),
            &optimal.selected,
            None,
        )
        .unwrap_or_else(|| panic!("historical integrated failed on sample {sample}"));
        let dominance = solve_quality_integrated_dominance_bounded(
            &cases,
            solution_count,
            optimal.selected.len(),
            &optimal.selected,
            None,
        )
        .unwrap_or_else(|| panic!("dominance integrated failed on sample {sample}"));
        let BoundedCoverResult::Proven(historical) = historical else {
            unreachable!();
        };
        let BoundedCoverResult::Proven(dominance) = dominance else {
            unreachable!();
        };
        assert_eq!(
            dominance.selected, historical.selected,
            "selected sample {sample}"
        );
        assert_eq!(
            dominance.quality, historical.quality,
            "quality sample {sample}"
        );
    }
}

#[test]
fn integrated_dominance_timeout_incumbent_is_not_a_parity_contract() {
    // Candidate dominance is exact when the search finishes, but it changes
    // choose_case/branch traversal.  At a small common budget the incumbent
    // may differ, which is why production discards a timed-out dominance search.
    let cases = vec![
        vec![(0, 33), (1, 7), (4, 17)],
        vec![(0, 5), (2, 33), (4, 9)],
        vec![(1, 20), (2, 12), (3, 33)],
        vec![(0, 11), (3, 18), (4, 17)],
    ];
    let expected = solve_cover_optimal(&cases, 5).unwrap();
    let historical = solve_quality_integrated_bounded(
        &cases,
        5,
        expected.selected.len(),
        &expected.selected,
        Some(4),
    )
    .unwrap();
    let dominance = solve_quality_integrated_dominance_bounded(
        &cases,
        5,
        expected.selected.len(),
        &expected.selected,
        Some(4),
    )
    .unwrap();
    assert!(matches!(historical, BoundedCoverResult::BudgetExceeded(_)));
    assert!(matches!(dominance, BoundedCoverResult::BudgetExceeded(_)));
    // No equality assertion by design: only completed dominance searches
    // are a valid replacement for the historical Fast path.
}

/// Regression for #5: a single distinct quality level must still resolve the
/// final stable candidate-ID objective instead of returning the seed.
#[test]
fn fixed_count_zero_quality_resolves_stable_id_tie() {
    // One case, two interchangeable candidates, all-zero quality.
    let cases = vec![vec![(0, 0), (1, 0)]];
    let result = solve_quality_threshold(&cases, 2, 1, &[1]).unwrap();
    assert_eq!(result.selected, vec![0]);
    assert_eq!(result.quality, vec![0]);
}

/// Regression for #5: positive constant quality reaches the same early
/// return as all-zero quality, so it must be corrected as well.
#[test]
fn fixed_count_positive_constant_quality_resolves_stable_id_tie() {
    let cases = vec![vec![(0, 1), (1, 1)]];
    let result = solve_quality_threshold(&cases, 2, 1, &[1]).unwrap();
    assert_eq!(result.selected, vec![0]);
    assert_eq!(result.quality, vec![1]);
}

/// Regression for #5 where the stable-ID objective is not reachable by any
/// greedy lowest-ID rule: the two minimum 2-covers are [0, 3] and [1, 2],
/// no candidate dominates on coverage another, and [0, 1] is not a cover.
#[test]
fn fixed_count_constant_quality_picks_lex_smallest_of_several_k_covers() {
    let cases = vec![
        vec![(0, 5), (1, 5)],
        vec![(0, 5), (2, 5)],
        vec![(1, 5), (3, 5)],
        vec![(2, 5), (3, 5)],
    ];
    // The noncanonical seed is the other minimum 2-cover.
    let result = solve_quality_threshold(&cases, 4, 2, &[1, 2]).unwrap();
    assert_eq!(result.selected, vec![0, 3]);
    assert_eq!(result.quality, vec![5, 5, 5, 5]);

    // Independent of the seed, and equal to the integrated search, which
    // already resolved this tie before the correction.
    let from_canonical_seed = solve_quality_threshold(&cases, 4, 2, &[0, 3]).unwrap();
    assert_eq!(from_canonical_seed.selected, result.selected);
    assert_eq!(from_canonical_seed.quality, result.quality);
    let integrated = solve_quality_integrated(&cases, 4, 2, &[1, 2]).unwrap();
    assert_eq!(integrated.selected, result.selected);
    assert_eq!(integrated.quality, result.quality);
}

/// Single-level fixed-K must equal a brute-force lexicographically smallest
/// K-cover on random small matrices, for zero and positive constant quality.
#[test]
fn single_level_fixed_count_matches_brute_force_lex_minimum() {
    let mut state = 0x5f37_59dfu32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    let mut checked = 0;
    for sample in 0..200 {
        let solution_count = 3 + (next() % 4) as usize;
        let case_count = 2 + (next() % 4) as usize;
        let quality = if sample % 2 == 0 { 0 } else { 7 };
        let mut cases: Vec<Vec<(u32, u32)>> = Vec::with_capacity(case_count);
        let mut usable = true;
        for _ in 0..case_count {
            let mut ids: Vec<u32> = (0..solution_count as u32)
                .filter(|_| next() % 2 == 0)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            if ids.is_empty() {
                usable = false;
                break;
            }
            cases.push(ids.into_iter().map(|id| (id, quality)).collect());
        }
        if !usable {
            continue;
        }
        let Some(size_result) = solve_cover_size(&cases, solution_count) else {
            continue;
        };
        let cover_size = size_result.selected.len();
        if cover_size == 0 || cover_size > 3 {
            continue;
        }

        // Brute force every exactly-K cover; keep the lex-smallest as the
        // expected answer and the lex-largest as a deliberately
        // noncanonical seed.
        let mut covers: Vec<Vec<u32>> = Vec::new();
        let mut combo = vec![0usize; cover_size];
        fn enumerate(
            start: usize,
            depth: usize,
            combo: &mut Vec<usize>,
            solution_count: usize,
            cases: &[Vec<(u32, u32)>],
            covers: &mut Vec<Vec<u32>>,
        ) {
            if depth == combo.len() {
                let selected: Vec<u32> = combo.iter().map(|&id| id as u32).collect();
                if cases
                    .iter()
                    .all(|case| case.iter().any(|&(id, _)| selected.contains(&id)))
                {
                    covers.push(selected);
                }
                return;
            }
            for id in start..solution_count {
                combo[depth] = id;
                enumerate(id + 1, depth + 1, combo, solution_count, cases, covers);
            }
        }
        enumerate(0, 0, &mut combo, solution_count, &cases, &mut covers);
        covers.sort_unstable();
        let expected = covers.first().expect("a K-cover exists").clone();
        let worst_seed = covers.last().expect("a K-cover exists").clone();

        for seed in [&size_result.selected, &worst_seed] {
            let actual = solve_quality_threshold(&cases, solution_count, cover_size, seed).unwrap();
            assert_eq!(actual.selected, expected, "sample {sample}");
            assert_eq!(
                actual.quality,
                vec![quality; cases.len()],
                "sample {sample}"
            );
        }
        if covers.len() > 1 {
            checked += 1;
        }
    }
    assert!(
        checked > 20,
        "expected many multi-cover samples, got {checked}"
    );
}

/// Keeping the single level (#5) also makes a one-entry locked prefix
/// reachable, where it was previously ignored along with the whole search.
/// The only achievable target is "every case good", and the fully locked
/// branch must still return the lexicographically smallest K-cover.
#[test]
fn single_level_fully_locked_prefix_resolves_stable_id_tie() {
    let cases = vec![
        vec![(0, 3), (1, 3)],
        vec![(0, 3), (2, 3)],
        vec![(1, 3), (3, 3)],
        vec![(2, 3), (3, 3)],
    ];
    let all_good = cases.len() as u32;
    let result =
        solve_quality_threshold_with_locked_prefix(&cases, 4, 2, &[1, 2], &[all_good]).unwrap();
    assert_eq!(result.selected, vec![0, 3]);
    assert_eq!(result.quality, vec![3, 3, 3, 3]);

    // An unreachable locked target is still rejected rather than silently
    // returning the seed.
    assert!(
        solve_quality_threshold_with_locked_prefix(&cases, 4, 2, &[1, 2], &[all_good - 1])
            .is_none()
    );
}

#[test]
fn fully_locked_prefix_still_resolves_stable_id_tie() {
    // Candidate 1 strictly dominates on coverage candidate 0, but when the
    // quality vector is already locked, [0,2] is the stable-ID winner.
    let cases = vec![
        vec![(0, 1), (1, 1)],
        vec![(1, 1), (2, 1)],
        vec![(2, 2), (3, 2)],
    ];
    let result = solve_quality_threshold_with_locked_prefix(&cases, 4, 2, &[1, 2], &[1]).unwrap();
    assert_eq!(result.selected, vec![0, 2]);
    assert_eq!(result.quality, vec![1, 1, 2]);
}

#[test]
fn histogram_rank_compression_handles_sparse_u32_qualities() {
    let cases = vec![
        vec![(0, 0), (1, u32::MAX)],
        vec![(0, 1_000_000), (1, u32::MAX - 1)],
    ];
    let mut state = QualityHistogramState::build(&cases, 2, &[0]);
    assert_eq!(
        state.quality_values,
        vec![0, 1_000_000, u32::MAX - 1, u32::MAX]
    );
    assert_eq!(state.quality_vector(), vec![0, 1_000_000]);
    let before = state.histogram.clone();
    state.push(1);
    assert_eq!(state.quality_vector(), vec![u32::MAX - 1, u32::MAX]);
    state.pop(1);
    assert_eq!(state.histogram, before);
}

#[test]
fn histogram_prefix_max_stack_restores_hidden_values_and_duplicate_rows() {
    let cases = vec![
        vec![(0, 2), (1, 9), (2, 4), (3, 9)],
        vec![(0, 2), (1, 9), (2, 4), (3, 9)],
        vec![(0, 0), (2, u32::MAX)],
    ];
    let mut selected = vec![0];
    let mut state = QualityHistogramState::build(&cases, 4, &selected);
    for id in [1, 2, 3] {
        selected.push(id);
        state.push(id);
        assert_eq!(state.quality_vector(), quality_vector(&cases, &selected, 4));
    }
    for id in [3, 2, 1] {
        state.pop(id);
        selected.pop();
        assert_eq!(state.quality_vector(), quality_vector(&cases, &selected, 4));
    }
}

#[test]
fn adaptive_histogram_matches_naive_fixed_k_on_random_matrices_and_budgets() {
    let mut state = 0x8d12_3a77u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    let quality_pool = [0u32, 1, 3, 5, 5, 17, 1_000_000, u32::MAX];
    let mut checked = 0;
    for sample in 0..180 {
        let solution_count = 3 + (next() % 4) as usize;
        let case_count = 2 + (next() % 5) as usize;
        let mut cases = Vec::with_capacity(case_count);
        let mut usable = true;
        for _ in 0..case_count {
            let mut ids: Vec<u32> = (0..solution_count as u32)
                .filter(|_| next() % 3 != 0)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            if ids.is_empty() {
                usable = false;
                break;
            }
            cases.push(
                ids.into_iter()
                    .map(|id| (id, quality_pool[next() as usize % quality_pool.len()]))
                    .collect::<Vec<_>>(),
            );
        }
        if !usable {
            continue;
        }
        let Some(size_result) = solve_cover_size(&cases, solution_count) else {
            continue;
        };
        let cover_size = size_result.selected.len();
        if cover_size == 0 {
            continue;
        }
        for budget in [Some(32), Some(64), Some(127), None] {
            let histogram = solve_quality_integrated_bounded_with_histogram_switch(
                &cases,
                solution_count,
                cover_size,
                &size_result.selected,
                budget,
                1,
                false,
            )
            .unwrap();
            let naive = solve_quality_integrated_bounded_with_histogram_switch(
                &cases,
                solution_count,
                cover_size,
                &size_result.selected,
                budget,
                u64::MAX,
                false,
            )
            .unwrap();
            assert_eq!(histogram, naive, "sample={sample} budget={budget:?}");
        }
        checked += 1;
    }
    assert!(
        checked > 100,
        "expected broad randomized coverage, got {checked}"
    );
}

#[test]
fn production_histogram_threshold_activates_after_many_complete_covers() {
    // Every minimum cover chooses one solution from each side, yielding
    // exactly 8 * 8 = 64 distinct K=2 covers. This exercises the production
    // switch threshold rather than a test-only forced activation.
    let mut left = Vec::new();
    let mut right = Vec::new();
    for id in 0..8u32 {
        left.push((id, id + 1));
    }
    for id in 8..16u32 {
        right.push((id, id - 7));
    }
    let cases = vec![left, right];
    let seed = vec![0, 8];
    let adaptive = solve_quality_integrated_bounded_with_histogram_switch(
        &cases,
        16,
        2,
        &seed,
        None,
        QUALITY_HISTOGRAM_SWITCH_COMPLETE_COVERS,
        false,
    )
    .unwrap();
    let naive = solve_quality_integrated_bounded_with_histogram_switch(
        &cases,
        16,
        2,
        &seed,
        None,
        u64::MAX,
        false,
    )
    .unwrap();
    assert_eq!(adaptive, naive);
    match adaptive {
        BoundedCoverResult::Proven(result) => {
            assert_eq!(result.selected, vec![7, 15]);
            assert_eq!(result.quality, vec![8, 8]);
        }
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}

#[test]
fn adaptive_histogram_matches_naive_optimal_cover_on_random_matrices() {
    let mut state = 0x4142_1356u32;
    let mut next = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        state
    };
    let quality_pool = [0u32, 1, 2, 7, 7, 99, 1_000_000, u32::MAX];
    let mut checked = 0;
    for sample in 0..140 {
        let solution_count = 3 + (next() % 4) as usize;
        let case_count = 1 + (next() % 5) as usize;
        let mut cases = Vec::with_capacity(case_count);
        let mut usable = true;
        for _ in 0..case_count {
            let mut ids: Vec<u32> = (0..solution_count as u32)
                .filter(|_| next() % 3 != 0)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            if ids.is_empty() {
                usable = false;
                break;
            }
            cases.push(
                ids.into_iter()
                    .map(|id| (id, quality_pool[next() as usize % quality_pool.len()]))
                    .collect::<Vec<_>>(),
            );
        }
        if !usable {
            continue;
        }
        let adaptive = solve_cover_optimal_with_histogram_switch(&cases, solution_count, 1);
        let naive = solve_cover_optimal_with_histogram_switch(&cases, solution_count, u64::MAX);
        assert_eq!(adaptive, naive, "sample={sample}");
        checked += 1;
    }
    assert!(
        checked > 80,
        "expected broad randomized coverage, got {checked}"
    );
}

#[test]
fn cover_dominators_budget_fallback_and_equivalence() {
    // 1) Synthetic dense 1-row matrix (1,536 candidates, single quality level):
    // skips precomputation (need_levels == 1) and handles zero-budget without allocation spike.
    let single_row = vec![(0..1536u32).map(|id| (id, 1u32)).collect::<Vec<_>>()];
    let res = solve_quality_threshold_bounded(&single_row, 1536, 1, &[1535], None).unwrap();
    assert_eq!(
        res,
        BoundedCoverResult::Proven(CoverResult {
            selected: vec![0],
            quality: vec![1],
            searched_states: 2,
        })
    );
    let zero_budget =
        solve_quality_threshold_bounded(&single_row, 1536, 1, &[1535], Some(0)).unwrap();
    assert_eq!(
        zero_budget,
        BoundedCoverResult::BudgetExceeded(CoverResult {
            selected: vec![1535],
            quality: vec![1],
            searched_states: 0,
        })
    );

    // 2) Multi-level dense 1-row matrix exceeding COVER_DOMINATOR_PAIR_BUDGET:
    // 400 identical-coverage candidates -> 400 * 399 = 159,600 > 131,072 pairs => returns None
    // and falls back to on-demand scanning while preserving exact quality optimality.
    let multi_dense = vec![(0..400u32).map(|id| (id, 1 + (id % 3))).collect::<Vec<_>>()];
    let (cov, pop, pivots) = full_base_coverage(&multi_dense, 400);
    assert!(
        try_compute_cover_dominators(&multi_dense, &cov, &pop, &pivots).is_none(),
        "dense matrix above pair budget must fall back to on-demand scan"
    );
    let multi_res = solve_quality_threshold_bounded(&multi_dense, 400, 1, &[399], None).unwrap();
    assert_eq!(
        multi_res,
        BoundedCoverResult::Proven(CoverResult {
            selected: vec![2],
            quality: vec![3],
            searched_states: 6,
        })
    );

    // 3) Cached vs on-demand equivalence on multi-level matrices within budget.
    let mut rng = 0x9e37_79b9u32;
    let mut next = || {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        rng
    };
    for sample in 0..40 {
        let sol_count = 6 + (next() % 10) as usize;
        let row_count = 4 + (next() % 8) as usize;
        let mut raw = Vec::with_capacity(row_count);
        for _ in 0..row_count {
            let mut row = Vec::new();
            for id in 0..sol_count as u32 {
                if next() % 3 != 0 {
                    row.push((id, 1 + (next() % 4)));
                }
            }
            if row.is_empty() {
                row.push((next() % sol_count as u32, 1));
            }
            raw.push(row);
        }
        let normalized = normalize_quality_cases(&raw, sol_count).unwrap();
        let weighted = compress_weighted_rows(&normalized);
        let mut levels: Vec<u32> = weighted
            .iter()
            .flat_map(|(r, _)| r.iter().map(|&(_, q)| q))
            .collect();
        levels.sort_unstable();
        levels.dedup();
        if levels.len() > 1 {
            levels.remove(0);
        }
        let threshold_data: Vec<QualityThresholdData> = levels
            .iter()
            .map(|&t| QualityThresholdData::build_weighted(&weighted, sol_count, t))
            .collect();
        let (cov, pop, pivots) = full_base_coverage(&normalized, sol_count);
        let doms = try_compute_cover_dominators(&normalized, &cov, &pop, &pivots)
            .expect("small matrix must stay within dominator pair budget");
        for through in 0..threshold_data.len() {
            for stable_tie in [false, true] {
                let cached = threshold_static_active_candidates(
                    &normalized,
                    None,
                    &pop,
                    None,
                    Some(&doms),
                    &threshold_data,
                    through,
                    stable_tie,
                );
                let on_demand = threshold_static_active_candidates(
                    &normalized,
                    Some(&cov),
                    &pop,
                    Some(&pivots),
                    None,
                    &threshold_data,
                    through,
                    stable_tie,
                );
                assert_eq!(
                    cached, on_demand,
                    "sample={sample} through={through} stable_tie={stable_tie}"
                );
            }
        }
    }
}

#[test]
fn quality_histogram_state_uses_per_class_stack_capacity() {
    // 200 distinct degree-2 row classes with max_depth=150:
    // per-class stack capacity is 200 * (2 + 1) = 600 instead of 200 * 151 = 30,200.
    let cases: Vec<Vec<(u32, u32)>> = (0..200u32)
        .map(|i| vec![(2 * i, 1 + (i % 5)), (2 * i + 1, 2 + (i % 7))])
        .collect();
    let mut state = QualityHistogramState::build_with_depth(&cases, 400, &[], 150);
    assert_eq!(state.active_stack.len(), 200 * 3);

    // Push both candidates of several classes (hitting full per-class capacity deg=2) and pop back.
    let mut chosen = Vec::new();
    for sol in [0u32, 1, 2, 3, 198, 199] {
        state.push(sol);
        chosen.push(sol);
        assert_eq!(state.quality_vector(), quality_vector(&cases, &chosen, 400));
    }
    while let Some(sol) = chosen.pop() {
        state.pop(sol);
        assert_eq!(state.quality_vector(), quality_vector(&cases, &chosen, 400));
    }

    // Integrated histogram switch with class_deg < best_count (deg=2 vs best_count=5) and >= 64 covers.
    let mut sparse_cases = Vec::new();
    for g in 0..4u32 {
        sparse_cases.push(vec![(2 * g, 1 + g), (2 * g + 1, 5 + g)]);
    }
    sparse_cases.push(vec![(8, 1), (9, 2), (10, 3), (11, 4)]);
    let seed = vec![0, 2, 4, 6, 8];
    let adaptive = solve_quality_integrated_bounded_with_histogram_switch(
        &sparse_cases,
        12,
        5,
        &seed,
        None,
        1,
        false,
    )
    .unwrap();
    let naive = solve_quality_integrated_bounded_with_histogram_switch(
        &sparse_cases,
        12,
        5,
        &seed,
        None,
        u64::MAX,
        false,
    )
    .unwrap();
    assert_eq!(adaptive, naive);
    match adaptive {
        BoundedCoverResult::Proven(result) => {
            assert_eq!(result.selected, vec![1, 3, 5, 7, 11]);
            assert_eq!(result.quality, vec![4, 5, 6, 7, 8]);
        }
        BoundedCoverResult::BudgetExceeded(_) => unreachable!(),
    }
}

#[test]
fn top_available_gain_sum_saturates_without_overflow_for_large_u32_gains() {
    let gains = vec![1u32 << 31; 70];
    let active_ids: Vec<usize> = (0..70).collect();
    let selected = vec![false; 70];
    let excluded = vec![false; 70];
    for slots in [2usize, 4, 8, 16, 64, 65] {
        let (sum, best) =
            top_available_gain_sum_and_max(&gains, &active_ids, &selected, &excluded, slots);
        assert_eq!(sum, u32::MAX, "slots={slots}");
        assert_eq!(best, 1u32 << 31, "slots={slots}");
    }
}
