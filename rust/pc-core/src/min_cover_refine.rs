use crate::FastMap;

#[inline]
fn merged_ids_less(base: &[u32], x: u32, y: u32, other: &[u32]) -> bool {
    let mut bi = 0usize;
    let mut added = 0u8;
    for &oth in other {
        let next = match added {
            0 => x,
            1 => y,
            _ => u32::MAX,
        };
        let id = if bi < base.len() && (added >= 2 || base[bi] < next) {
            let v = base[bi];
            bi += 1;
            v
        } else {
            added += 1;
            next
        };
        if id != oth {
            return id < oth;
        }
    }
    false
}

#[inline]
fn compare_histograms(a: &[u32], b: &[u32]) -> i32 {
    for (&av, &bv) in a.iter().zip(b) {
        if av != bv {
            return if av < bv { 1 } else { -1 };
        }
    }
    0
}

fn histogram_to_quality_vector(histogram: &[u32], quality_values: &[u32]) -> Vec<u32> {
    let total: usize = histogram.iter().map(|&c| c as usize).sum();
    let mut out = Vec::with_capacity(total);
    for (rank, &count) in histogram.iter().enumerate() {
        out.extend(std::iter::repeat_n(quality_values[rank], count as usize));
    }
    out
}

fn selected_quality_histogram(
    selected: &[u32],
    cand_offsets: &[u32],
    cand_entries: &[(u32, u32)],
    case_count: usize,
    rank_count: usize,
    weights: &[u32],
) -> Vec<u32> {
    let mut best = vec![0u32; case_count];
    for &id in selected {
        let start = cand_offsets[id as usize] as usize;
        let end = cand_offsets[id as usize + 1] as usize;
        for &(ci_u32, q) in &cand_entries[start..end] {
            let ci = ci_u32 as usize;
            if q > best[ci] {
                best[ci] = q;
            }
        }
    }
    let mut histogram = vec![0u32; rank_count];
    for ci in 0..case_count {
        histogram[best[ci] as usize] += weights[ci];
    }
    histogram
}

#[inline]
fn find_min_nonzero_rank(histogram: &[u32]) -> usize {
    if histogram.is_empty() || histogram[0] != 0 {
        return 0;
    }
    for (r, &c) in histogram.iter().enumerate().skip(1) {
        if c != 0 {
            return r;
        }
    }
    0
}

fn recompute_rank_weights(
    solution_count: usize,
    cand_offsets: &[u32],
    cand_entries: &[(u32, u32)],
    weights: &[u32],
    r_min: u32,
    w_ge: &mut [u32],
    w_gt: &mut [u32],
) {
    for id in 0..solution_count {
        let start = cand_offsets[id] as usize;
        let end = cand_offsets[id + 1] as usize;
        let mut ge = 0u32;
        let mut gt = 0u32;
        for &(ci, q) in &cand_entries[start..end] {
            if q >= r_min {
                let w = weights[ci as usize];
                ge += w;
                if q > r_min {
                    gt += w;
                }
            }
        }
        w_ge[id] = ge;
        w_gt[id] = gt;
    }
}

/// Deterministic 2-for-2 local quality refinement on a CSR matrix.
/// Matches `src/min-cover-quality-refine.mjs` bit-for-bit (selected IDs,
/// sorted quality vector, and pass count) using sparse CSR and 64-bit masks.
pub fn refine_minimum_cover_quality_csr(
    offsets: &[u32],
    ids: &[u32],
    qualities: &[u32],
    solution_count: usize,
    initial_selected: &[u32],
    max_passes: usize,
) -> Option<(Vec<u32>, Vec<u32>, u32)> {
    if offsets.is_empty() || offsets[0] != 0 || offsets[offsets.len() - 1] as usize != ids.len() {
        return None;
    }
    if qualities.len() != ids.len() {
        return None;
    }
    if initial_selected.iter().any(|&id| id as usize >= solution_count) {
        return None;
    }
    let in_row_count = offsets.len() - 1;
    if in_row_count == 0 {
        let mut selected = initial_selected.to_vec();
        selected.sort_unstable();
        return Some((selected, Vec::new(), 0));
    }

    // Step 1: Canonicalize rows (sort by id, dedup keeping max quality) and
    // collapse duplicate rows when in_row_count >= 128.
    let dedup = in_row_count >= 128;
    let mut row_offsets: Vec<u32> = Vec::with_capacity(in_row_count + 1);
    let mut row_ids: Vec<u32> = Vec::with_capacity(ids.len());
    let mut row_quals: Vec<u32> = Vec::with_capacity(ids.len());
    let mut weights: Vec<u32> = Vec::with_capacity(in_row_count);
    let mut classes: FastMap<Vec<(u32, u32)>, usize> = FastMap::default();
    if dedup {
        classes.reserve(in_row_count);
    }
    let mut tmp: Vec<(u32, u32)> = Vec::new();
    let mut max_quality = 0u32;
    row_offsets.push(0);

    for r in 0..in_row_count {
        let start = offsets[r] as usize;
        let end = offsets[r + 1] as usize;
        if start > end || end > ids.len() {
            return None;
        }
        tmp.clear();
        for e in start..end {
            let id = ids[e];
            if id as usize >= solution_count {
                return None;
            }
            tmp.push((id, qualities[e]));
        }
        tmp.sort_unstable_by_key(|&(id, _)| id);
        let mut write = 0usize;
        for read in 0..tmp.len() {
            let (id, q) = tmp[read];
            if write > 0 && tmp[write - 1].0 == id {
                if q > tmp[write - 1].1 {
                    tmp[write - 1].1 = q;
                }
            } else {
                tmp[write] = (id, q);
                write += 1;
            }
        }
        tmp.truncate(write);

        if dedup {
            if let Some(&existing) = classes.get(&tmp) {
                weights[existing] += 1;
                continue;
            }
            let idx = weights.len();
            classes.insert(tmp.clone(), idx);
        }
        for &(id, q) in &tmp {
            row_ids.push(id);
            row_quals.push(q);
            if q > max_quality {
                max_quality = q;
            }
        }
        weights.push(1);
        row_offsets.push(row_ids.len() as u32);
    }

    let case_count = weights.len();
    let unique_edges = row_ids.len();

    // Rank-compress quality values with 0 always at rank 0.
    let quality_values: Vec<u32>;
    if max_quality <= 65536 {
        let mut present = vec![false; max_quality as usize + 1];
        present[0] = true;
        for &q in &row_quals {
            present[q as usize] = true;
        }
        let mut qv = Vec::new();
        let mut rank_lut = vec![0u32; max_quality as usize + 1];
        for (q, &p) in present.iter().enumerate() {
            if p {
                rank_lut[q] = qv.len() as u32;
                qv.push(q as u32);
            }
        }
        for q in &mut row_quals {
            *q = rank_lut[*q as usize];
        }
        quality_values = qv;
    } else {
        let mut qv = Vec::with_capacity(unique_edges + 1);
        qv.push(0);
        qv.extend_from_slice(&row_quals);
        qv.sort_unstable();
        qv.dedup();
        let mut rank_of: FastMap<u32, u32> = FastMap::default();
        rank_of.reserve(qv.len());
        for (r, &v) in qv.iter().enumerate() {
            rank_of.insert(v, r as u32);
        }
        for q in &mut row_quals {
            *q = rank_of[q];
        }
        quality_values = qv;
    }
    let rank_count = quality_values.len();

    // Build candidate-indexed sparse CSR and forced flags.
    let mut cand_deg = vec![0u32; solution_count];
    let mut forced = vec![false; solution_count];
    for ci in 0..case_count {
        let start = row_offsets[ci] as usize;
        let end = row_offsets[ci + 1] as usize;
        if end - start == 1 {
            forced[row_ids[start] as usize] = true;
        }
        for e in start..end {
            cand_deg[row_ids[e] as usize] += 1;
        }
    }
    let mut cand_offsets = vec![0u32; solution_count + 1];
    let mut cand_write = vec![0u32; solution_count];
    let mut pos = 0u32;
    for id in 0..solution_count {
        cand_offsets[id] = pos;
        cand_write[id] = pos;
        pos += cand_deg[id];
    }
    cand_offsets[solution_count] = pos;

    let mut cand_entries = vec![(0u32, 0u32); unique_edges];
    for ci in 0..case_count {
        let start = row_offsets[ci] as usize;
        let end = row_offsets[ci + 1] as usize;
        for e in start..end {
            let id = row_ids[e] as usize;
            let wp = cand_write[id] as usize;
            cand_write[id] += 1;
            cand_entries[wp] = (ci as u32, row_quals[e]);
        }
    }

    let mut selected = initial_selected.to_vec();
    selected.sort_unstable();
    let mut best_histogram = selected_quality_histogram(
        &selected,
        &cand_offsets,
        &cand_entries,
        case_count,
        rank_count,
        &weights,
    );
    if selected.len() < 2 {
        let qv = histogram_to_quality_vector(&best_histogram, &quality_values);
        return Some((selected, qv, 0));
    }

    let k = selected.len();
    let mut cover_count = vec![0u32; case_count];
    let mut selected_set = vec![false; solution_count];
    let mut selected_slot = vec![-1i32; solution_count];
    let mut top3_id = vec![-1i32; case_count * 3];
    let mut top3_q = vec![0u32; case_count * 3];
    let mut full_quality = vec![0u32; case_count];
    let mut full_histogram = vec![0u32; rank_count];
    let mut owned_counts = vec![0u32; k];
    let mut owned_offsets = vec![0u32; k + 1];
    let mut owned_write = vec![0u32; k];
    let mut owned_cases = vec![0u32; case_count];

    let mut base_quality = vec![0u32; case_count];
    let mut base_histogram = vec![0u32; rank_count];
    let mut base_dirty = Vec::with_capacity(case_count);
    let mut x_histogram = vec![0u32; rank_count];
    let mut x_dirty: Vec<(usize, u32)> = Vec::with_capacity(case_count);
    let mut histogram = vec![0u32; rank_count];

    let mut ab_mark = vec![0u32; case_count];
    let mut missing_buf: Vec<u32> = Vec::with_capacity(case_count);
    let mut uncovered_seed: Vec<u32> = Vec::new();
    let mut contributes = vec![0u32; solution_count];
    let mut in_pivot = vec![0u32; solution_count];
    let mut candidates_buf: Vec<u32> = Vec::with_capacity(solution_count);
    let mut pivot_buf: Vec<u32> = Vec::with_capacity(solution_count);
    let mut missing_masks: Vec<u64> = Vec::new();
    let mut base_ids: Vec<u32> = Vec::with_capacity(k.saturating_sub(2));
    let mut y_w_ge_rmin = vec![0u32; solution_count];
    let mut y_w_gt_rmin = vec![0u32; solution_count];
    let mut cached_r_min = 0usize;
    let mut ab_token = 0u32;
    let mut pair_stamp = 0u32;

    let mut passes = 0u32;
    while (passes as usize) < max_passes {
        cover_count.fill(0);
        selected_set.fill(false);
        selected_slot.fill(-1);
        top3_id.fill(-1);
        top3_q.fill(0);

        for (si, &id_u32) in selected.iter().enumerate() {
            let id = id_u32 as usize;
            selected_set[id] = true;
            selected_slot[id] = si as i32;
            let start = cand_offsets[id] as usize;
            let end = cand_offsets[id + 1] as usize;
            for &(ci_u32, q) in &cand_entries[start..end] {
                let ci = ci_u32 as usize;
                cover_count[ci] += 1;
                let off = ci * 3;
                if top3_id[off] == -1 || q > top3_q[off] {
                    top3_id[off + 2] = top3_id[off + 1];
                    top3_q[off + 2] = top3_q[off + 1];
                    top3_id[off + 1] = top3_id[off];
                    top3_q[off + 1] = top3_q[off];
                    top3_id[off] = id as i32;
                    top3_q[off] = q;
                } else if top3_id[off + 1] == -1 || q > top3_q[off + 1] {
                    top3_id[off + 2] = top3_id[off + 1];
                    top3_q[off + 2] = top3_q[off + 1];
                    top3_id[off + 1] = id as i32;
                    top3_q[off + 1] = q;
                } else if top3_id[off + 2] == -1 || q > top3_q[off + 2] {
                    top3_id[off + 2] = id as i32;
                    top3_q[off + 2] = q;
                }
            }
        }

        let mut irredundant = true;
        let mut forced_anchor: Option<u32> = None;
        for &id_u32 in &selected {
            let id = id_u32 as usize;
            if forced_anchor.is_none() && forced[id] {
                forced_anchor = Some(id_u32);
            }
            if irredundant {
                let start = cand_offsets[id] as usize;
                let end = cand_offsets[id + 1] as usize;
                if !cand_entries[start..end]
                    .iter()
                    .any(|&(ci, _)| cover_count[ci as usize] == 1)
                {
                    irredundant = false;
                }
            }
        }

        full_histogram.fill(0);
        owned_counts.fill(0);
        uncovered_seed.clear();
        for ci in 0..case_count {
            if cover_count[ci] == 0 {
                uncovered_seed.push(ci as u32);
            }
            let off = ci * 3;
            let owner = top3_id[off];
            let q0 = if owner == -1 { 0 } else { top3_q[off] };
            full_quality[ci] = q0;
            base_quality[ci] = q0;
            full_histogram[q0 as usize] += weights[ci];
            if owner != -1 {
                owned_counts[selected_slot[owner as usize] as usize] += 1;
            }
        }
        let mut own_pos = 0u32;
        for si in 0..k {
            owned_offsets[si] = own_pos;
            owned_write[si] = own_pos;
            own_pos += owned_counts[si];
        }
        owned_offsets[k] = own_pos;
        for ci in 0..case_count {
            let owner = top3_id[ci * 3];
            if owner != -1 {
                let slot = selected_slot[owner as usize] as usize;
                let wp = owned_write[slot] as usize;
                owned_write[slot] += 1;
                owned_cases[wp] = ci as u32;
            }
        }

        let mut best_move = false;
        let mut pass_histogram = best_histogram.clone();
        let mut pass_selected = selected.clone();
        let mut r_min_pass = find_min_nonzero_rank(&pass_histogram);
        if r_min_pass != 0 && r_min_pass != cached_r_min {
            recompute_rank_weights(
                solution_count,
                &cand_offsets,
                &cand_entries,
                &weights,
                r_min_pass as u32,
                &mut y_w_ge_rmin,
                &mut y_w_gt_rmin,
            );
            cached_r_min = r_min_pass;
        }

        for ai in 0..k {
            let a_u32 = selected[ai];
            let a = a_u32 as usize;
            let a_start = cand_offsets[a] as usize;
            let a_end = cand_offsets[a + 1] as usize;
            let a_forced = forced[a];

            for bi in (ai + 1)..k {
                let b_u32 = selected[bi];
                let b = b_u32 as usize;
                let b_forced = forced[b];
                if a_forced && b_forced {
                    continue;
                }
                if irredundant
                    && (a_forced || b_forced)
                    && Some(if a_forced { a_u32 } else { b_u32 }) != forced_anchor
                {
                    continue;
                }

                ab_token = ab_token.wrapping_add(1);
                if ab_token == 0 {
                    ab_mark.fill(0);
                    ab_token = 1;
                }
                missing_buf.clear();
                missing_buf.extend_from_slice(&uncovered_seed);
                for &(ci_u32, _) in &cand_entries[a_start..a_end] {
                    let ci = ci_u32 as usize;
                    let cc = cover_count[ci];
                    if cc == 1 {
                        missing_buf.push(ci_u32);
                    } else if cc == 2 {
                        ab_mark[ci] = ab_token;
                    }
                }
                let b_start = cand_offsets[b] as usize;
                let b_end = cand_offsets[b + 1] as usize;
                for &(ci_u32, _) in &cand_entries[b_start..b_end] {
                    let ci = ci_u32 as usize;
                    let cc = cover_count[ci];
                    if cc == 1 || (cc == 2 && ab_mark[ci] == ab_token) {
                        missing_buf.push(ci_u32);
                    }
                }
                if missing_buf.is_empty() {
                    continue;
                }
                // Sort missing cases by ascending row length so the first uncovered
                // bit for any candidate `x` is immediately the sparsest partner case.
                missing_buf.sort_unstable_by_key(|&ci| {
                    let c = ci as usize;
                    row_offsets[c + 1] - row_offsets[c]
                });

                let missing_len = missing_buf.len();
                let words = missing_len.div_ceil(64);
                let mask_len = solution_count * words;
                if missing_masks.len() < mask_len {
                    missing_masks.resize(mask_len, 0);
                }
                pair_stamp = pair_stamp.wrapping_add(1);
                if pair_stamp == 0 {
                    contributes.fill(0);
                    in_pivot.fill(0);
                    pair_stamp = 1;
                }
                candidates_buf.clear();
                let mut pivot_ci = usize::MAX;
                let mut pivot_eligible_len = usize::MAX;

                if words == 1 {
                    for (mi, &ci_u32) in missing_buf.iter().enumerate() {
                        let ci = ci_u32 as usize;
                        let bit = 1u64 << mi;
                        let mut eligible_count = 0usize;
                        let r_start = row_offsets[ci] as usize;
                        let r_end = row_offsets[ci + 1] as usize;
                        for &id_u32 in &row_ids[r_start..r_end] {
                            let id = id_u32 as usize;
                            if selected_set[id] && id != a && id != b {
                                continue;
                            }
                            eligible_count += 1;
                            if contributes[id] != pair_stamp {
                                contributes[id] = pair_stamp;
                                candidates_buf.push(id_u32);
                                missing_masks[id] = bit;
                            } else {
                                missing_masks[id] |= bit;
                            }
                        }
                        if eligible_count < pivot_eligible_len {
                            pivot_eligible_len = eligible_count;
                            pivot_ci = ci;
                        }
                    }
                } else {
                    for (mi, &ci_u32) in missing_buf.iter().enumerate() {
                        let ci = ci_u32 as usize;
                        let word = mi >> 6;
                        let bit = 1u64 << (mi & 63);
                        let mut eligible_count = 0usize;
                        let r_start = row_offsets[ci] as usize;
                        let r_end = row_offsets[ci + 1] as usize;
                        for &id_u32 in &row_ids[r_start..r_end] {
                            let id = id_u32 as usize;
                            if selected_set[id] && id != a && id != b {
                                continue;
                            }
                            eligible_count += 1;
                            let base_off = id * words;
                            if contributes[id] != pair_stamp {
                                contributes[id] = pair_stamp;
                                candidates_buf.push(id_u32);
                                missing_masks[base_off..base_off + words].fill(0);
                            }
                            missing_masks[base_off + word] |= bit;
                        }
                        if eligible_count < pivot_eligible_len {
                            pivot_eligible_len = eligible_count;
                            pivot_ci = ci;
                        }
                    }
                }
                if pivot_eligible_len == 0 {
                    continue;
                }

                pivot_buf.clear();
                let p_start = row_offsets[pivot_ci] as usize;
                let p_end = row_offsets[pivot_ci + 1] as usize;
                for &id_u32 in &row_ids[p_start..p_end] {
                    let id = id_u32 as usize;
                    if selected_set[id] && id != a && id != b {
                        continue;
                    }
                    pivot_buf.push(id_u32);
                    in_pivot[id] = pair_stamp;
                }

                let rem = missing_len & 63;
                let last_mask = if rem == 0 { u64::MAX } else { (1u64 << rem) - 1 };
                let mut base_built = false;
                let mut base_ready = false;
                base_dirty.clear();

                for &x_u32 in &pivot_buf {
                    let x = x_u32 as usize;
                    let xm = x * words;
                    let mut partner_ci = usize::MAX;
                    for w in 0..words {
                        let target = if w + 1 == words { last_mask } else { u64::MAX };
                        let unc = (!missing_masks[xm + w]) & target;
                        if unc != 0 {
                            let mi = (w << 6) + unc.trailing_zeros() as usize;
                            partner_ci = missing_buf[mi] as usize;
                            break;
                        }
                    }

                    let mut x_ready = false;
                    x_dirty.clear();
                    let mut x_need_ge = 0u32;
                    let mut x_need_gt = 0u32;
                    let mx0 = missing_masks[xm];

                    let mut narrowed_ci = partner_ci;
                    if narrowed_ci == usize::MAX && r_min_pass != 0 {
                        if !base_ready {
                            base_histogram.copy_from_slice(&full_histogram);
                            let a_i32 = a as i32;
                            let b_i32 = b as i32;
                            for slot in [ai, bi] {
                                let os = owned_offsets[slot] as usize;
                                let oe = owned_offsets[slot + 1] as usize;
                                for &ci_u32 in &owned_cases[os..oe] {
                                    let ci = ci_u32 as usize;
                                    let off = ci * 3;
                                    let id1 = top3_id[off + 1];
                                    let new_q = if id1 != -1 {
                                        if id1 != a_i32 && id1 != b_i32 {
                                            top3_q[off + 1]
                                        } else {
                                            let id2 = top3_id[off + 2];
                                            if id2 != -1 && id2 != a_i32 && id2 != b_i32 {
                                                top3_q[off + 2]
                                            } else {
                                                0
                                            }
                                        }
                                    } else {
                                        0
                                    };
                                    let old_q = full_quality[ci];
                                    if new_q != old_q {
                                        let w = weights[ci];
                                        base_histogram[old_q as usize] -= w;
                                        base_histogram[new_q as usize] += w;
                                        base_quality[ci] = new_q;
                                        base_dirty.push(ci);
                                    }
                                }
                            }
                            base_ready = true;
                        }
                        x_histogram.copy_from_slice(&base_histogram);
                        let xs = cand_offsets[x] as usize;
                        let xe = cand_offsets[x + 1] as usize;
                        for &(ci_u32, q) in &cand_entries[xs..xe] {
                            let ci = ci_u32 as usize;
                            let old = base_quality[ci];
                            if q > old {
                                let w = weights[ci];
                                x_histogram[old as usize] -= w;
                                x_histogram[q as usize] += w;
                                x_dirty.push((ci, old));
                                base_quality[ci] = q;
                            }
                        }
                        x_ready = true;
                        x_need_ge = x_histogram[..r_min_pass].iter().sum();
                        x_need_gt = x_histogram[r_min_pass]
                            .saturating_sub(pass_histogram[r_min_pass]);
                        if x_need_ge > 0 {
                            let mut best_len = usize::MAX;
                            let r_min_u32 = r_min_pass as u32;
                            for &ci in &base_dirty {
                                if base_quality[ci] < r_min_u32 {
                                    let rlen = (row_offsets[ci + 1] - row_offsets[ci]) as usize;
                                    if rlen < best_len {
                                        best_len = rlen;
                                        narrowed_ci = ci;
                                    }
                                }
                            }
                        }
                    }

                    let y_slice: &[u32] = if narrowed_ci != usize::MAX {
                        &row_ids[row_offsets[narrowed_ci] as usize..row_offsets[narrowed_ci + 1] as usize]
                    } else {
                        &candidates_buf
                    };

                    for &y_u32 in y_slice {
                        let y = y_u32 as usize;
                        if y == x
                            || contributes[y] != pair_stamp
                            || (in_pivot[y] == pair_stamp && y < x)
                        {
                            continue;
                        }
                        if (x == a && y == b) || (x == b && y == a) {
                            continue;
                        }

                        if partner_ci != usize::MAX {
                            let ym = y * words;
                            if words == 1 {
                                if (mx0 | missing_masks[ym]) != last_mask {
                                    continue;
                                }
                            } else {
                                if (mx0 | missing_masks[ym]) != u64::MAX {
                                    continue;
                                }
                                let mut covers_missing = true;
                                for w in 1..words {
                                    let target = if w + 1 == words { last_mask } else { u64::MAX };
                                    if (missing_masks[xm + w] | missing_masks[ym + w]) != target {
                                        covers_missing = false;
                                        break;
                                    }
                                }
                                if !covers_missing {
                                    continue;
                                }
                            }
                        }

                        if !base_ready {
                            base_histogram.copy_from_slice(&full_histogram);
                            let a_i32 = a as i32;
                            let b_i32 = b as i32;
                            for slot in [ai, bi] {
                                let os = owned_offsets[slot] as usize;
                                let oe = owned_offsets[slot + 1] as usize;
                                for &ci_u32 in &owned_cases[os..oe] {
                                    let ci = ci_u32 as usize;
                                    let off = ci * 3;
                                    let id1 = top3_id[off + 1];
                                    let new_q = if id1 != -1 {
                                        if id1 != a_i32 && id1 != b_i32 {
                                            top3_q[off + 1]
                                        } else {
                                            let id2 = top3_id[off + 2];
                                            if id2 != -1 && id2 != a_i32 && id2 != b_i32 {
                                                top3_q[off + 2]
                                            } else {
                                                0
                                            }
                                        }
                                    } else {
                                        0
                                    };
                                    let old_q = full_quality[ci];
                                    if new_q != old_q {
                                        let w = weights[ci];
                                        base_histogram[old_q as usize] -= w;
                                        base_histogram[new_q as usize] += w;
                                        base_quality[ci] = new_q;
                                        base_dirty.push(ci);
                                    }
                                }
                            }
                            base_ready = true;
                        }

                        if !x_ready {
                            x_histogram.copy_from_slice(&base_histogram);
                            x_dirty.clear();
                            let xs = cand_offsets[x] as usize;
                            let xe = cand_offsets[x + 1] as usize;
                            for &(ci_u32, q) in &cand_entries[xs..xe] {
                                let ci = ci_u32 as usize;
                                let old = base_quality[ci];
                                if q > old {
                                    let w = weights[ci];
                                    x_histogram[old as usize] -= w;
                                    x_histogram[q as usize] += w;
                                    x_dirty.push((ci, old));
                                    base_quality[ci] = q;
                                }
                            }
                            x_ready = true;
                            if r_min_pass != 0 {
                                x_need_ge = x_histogram[..r_min_pass].iter().sum();
                                x_need_gt = x_histogram[r_min_pass]
                                    .saturating_sub(pass_histogram[r_min_pass]);
                            }
                        }

                        if r_min_pass != 0
                            && (y_w_ge_rmin[y] < x_need_ge || y_w_gt_rmin[y] < x_need_gt)
                        {
                            continue;
                        }

                        histogram.copy_from_slice(&x_histogram);
                        let ys = cand_offsets[y] as usize;
                        let ye = cand_offsets[y + 1] as usize;
                        for &(ci_u32, q) in &cand_entries[ys..ye] {
                            let ci = ci_u32 as usize;
                            let old = base_quality[ci];
                            if q > old {
                                let w = weights[ci];
                                histogram[old as usize] -= w;
                                histogram[q as usize] += w;
                            }
                        }

                        let cmp = compare_histograms(&histogram, &pass_histogram);
                        if cmp < 0 {
                            continue;
                        }
                        if !base_built {
                            base_ids.clear();
                            for (idx, &id) in selected.iter().enumerate() {
                                if idx != ai && idx != bi {
                                    base_ids.push(id);
                                }
                            }
                            base_built = true;
                        }
                        let (lo, hi) = if x_u32 < y_u32 {
                            (x_u32, y_u32)
                        } else {
                            (y_u32, x_u32)
                        };
                        if cmp > 0 || (cmp == 0 && merged_ids_less(&base_ids, lo, hi, &pass_selected))
                        {
                            best_move = true;
                            pass_histogram.copy_from_slice(&histogram);
                            pass_selected.clear();
                            pass_selected.extend_from_slice(&base_ids);
                            pass_selected.push(lo);
                            pass_selected.push(hi);
                            pass_selected.sort_unstable();
                            let new_r_min = find_min_nonzero_rank(&pass_histogram);
                            if new_r_min != r_min_pass {
                                r_min_pass = new_r_min;
                                if r_min_pass != 0 && r_min_pass != cached_r_min {
                                    recompute_rank_weights(
                                        solution_count,
                                        &cand_offsets,
                                        &cand_entries,
                                        &weights,
                                        r_min_pass as u32,
                                        &mut y_w_ge_rmin,
                                        &mut y_w_gt_rmin,
                                    );
                                    cached_r_min = r_min_pass;
                                }
                            }
                            if r_min_pass != 0 {
                                x_need_ge = x_histogram[..r_min_pass].iter().sum();
                                x_need_gt = x_histogram[r_min_pass]
                                    .saturating_sub(pass_histogram[r_min_pass]);
                            }
                        }
                    }

                    if x_ready {
                        for &(ci, prev) in &x_dirty {
                            base_quality[ci] = prev;
                        }
                    }
                }

                if base_ready {
                    for &ci in &base_dirty {
                        base_quality[ci] = full_quality[ci];
                    }
                }
            }
        }

        if !best_move {
            break;
        }
        selected = pass_selected;
        best_histogram = pass_histogram;
        passes += 1;
    }

    let qv = histogram_to_quality_vector(&best_histogram, &quality_values);
    Some((selected, qv, passes))
}
