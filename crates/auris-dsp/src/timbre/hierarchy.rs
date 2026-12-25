//! Ward linkage on weighted acoustic coordinates, scored on original Euclidean distances.

use super::distance;

pub(super) fn select(rows: &[Vec<f64>], ceiling: usize) -> Vec<usize> {
    let mut labels = cut(rows, ceiling.min(12), false);
    let coarse = labels.iter().max().map_or(0, |x| x + 1);
    let mut next = coarse;
    let mut groups = vec![Vec::new(); coarse];
    for (i, &label) in labels.iter().enumerate() {
        groups[label].push(i);
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    for members in groups {
        if next >= ceiling || members.len() < 24 {
            break;
        }
        // Spend the remaining colours on large families first. Evaluate their
        // separation locally so distant families cannot mask finer structure.
        // Roughly one candidate per two dozen sounds, with a bounded local search.
        let limit = members.len().div_ceil(22).min(7).min(ceiling - next + 1);
        next += subdivide(rows, &members, &mut labels, next, limit);
    }
    // A local cut can leave most of a large family together. Revisit its children
    // once, in order of total residual energy, not just population. Keep the same
    // local silhouette and minimum-size checks as for the first subdivision.
    if next < ceiling && next > coarse {
        let mut residuals = vec![Vec::new(); next];
        for (i, &label) in labels.iter().enumerate() {
            residuals[label].push(i);
        }
        let mut ranked: Vec<_> = residuals
            .into_iter()
            .map(|members| {
                let mut mean = vec![0.; rows[0].len()];
                for &i in &members {
                    for (m, x) in mean.iter_mut().zip(&rows[i]) {
                        *m += x;
                    }
                }
                for m in &mut mean {
                    *m /= members.len() as f64;
                }
                let error: f64 = members.iter().map(|&i| distance(&rows[i], &mean)).sum();
                (error, members)
            })
            .collect();
        let threshold = 2. * ranked.iter().map(|g| g.0).sum::<f64>() / ceiling as f64;
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (error, members) in ranked {
            if next >= ceiling || error <= threshold {
                break;
            }
            if members.len() < 48 {
                continue;
            }
            next += subdivide(rows, &members, &mut labels, next, 3.min(ceiling - next + 1));
        }
    }
    labels
}

fn subdivide(
    rows: &[Vec<f64>],
    members: &[usize],
    labels: &mut [usize],
    next: usize,
    limit: usize,
) -> usize {
    let subset: Vec<_> = members.iter().map(|&i| rows[i].clone()).collect();
    let local = cut(&subset, limit, true);
    for (&i, &child) in members.iter().zip(&local) {
        if child > 0 {
            labels[i] = next + child - 1;
        }
    }
    local.into_iter().max().unwrap_or(0)
}

fn cut(rows: &[Vec<f64>], ceiling: usize, local: bool) -> Vec<usize> {
    let n = rows.len();
    if n < 2 || ceiling == 1 {
        return vec![0; n];
    }
    let mut distances = vec![0.; n * n];
    let mut costs = vec![0.; n * n];
    for i in 0..n {
        for j in 0..i {
            let d = distance(&rows[i], &rows[j]);
            costs[i * n + j] = d;
            costs[j * n + i] = d;
            distances[i * n + j] = d.sqrt();
            distances[j * n + i] = distances[i * n + j];
        }
    }
    let mut sizes = vec![1usize; n];
    let mut active: Vec<_> = (0..n).collect();
    let mut owners = active.clone();
    let mut cuts = Vec::new();
    while active.len() > 1 {
        // Scan the active triangle in catalogue order for reproducible ties.
        let mut best = f64::INFINITY;
        let mut pair = (0, 1);
        for (p, &j) in active.iter().enumerate() {
            for &i in &active[..p] {
                if costs[j * n + i] < best {
                    best = costs[j * n + i];
                    pair = (i, j);
                }
            }
        }
        let k = active.len();
        if best > 0. && k <= ceiling && (k < n || n <= 3) {
            let labels: Vec<_> = owners
                .iter()
                .map(|i| active.binary_search(i).unwrap())
                .collect();
            let counts: Vec<_> = active.iter().map(|&i| sizes[i]).collect();
            let score = silhouette(&distances, &labels, &counts);
            // Reject weak subdivisions and isolated presets in the second pass.
            if !local || (score >= 0.06 && counts.iter().all(|&n| n >= 4)) {
                // A split that only peels off a few outliers leaves the main
                // family just as hard to browse. Discount that imbalance.
                let largest = *counts.iter().max().unwrap() as f64 / n as f64;
                let balance = if local { (1. - largest).min(0.6) } else { 1. };
                cuts.push((score * balance, labels));
            }
            if k <= 2 || (!local && k == 3) {
                break;
            }
        }
        let (a, b) = pair;
        // Lance-Williams update for squared Ward distances.
        active.retain(|&i| i != b);
        for &i in &active {
            if i == a {
                continue;
            }
            let (x, y, z) = (sizes[a] as f64, sizes[b] as f64, sizes[i] as f64);
            let cost =
                ((x + z) * costs[a * n + i] + (y + z) * costs[b * n + i] - z * best) / (x + y + z);
            costs[a * n + i] = cost.max(0.);
            costs[i * n + a] = costs[a * n + i];
        }
        sizes[a] += sizes[b];
        for owner in &mut owners {
            if *owner == b {
                *owner = a;
            }
        }
    }
    // Prefer the smallest cut within one silhouette point of the optimum.
    let max = cuts.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max);
    cuts.into_iter()
        .rev()
        .find(|c| c.0 >= max - 0.01)
        .map_or_else(|| vec![0; n], |c| c.1)
}

fn silhouette(distances: &[f64], labels: &[usize], counts: &[usize]) -> f64 {
    let n = labels.len();
    let mut sum = 0.;
    for (&own, row) in labels.iter().zip(distances.chunks_exact(n)) {
        if counts[own] == 1 {
            continue;
        }
        let mut totals = [0.; 12];
        for (&label, d) in labels.iter().zip(row) {
            totals[label] += d;
        }
        let a = totals[own] / (counts[own] - 1) as f64;
        let b = counts
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != own)
            .map(|(j, &count)| totals[j] / count as f64)
            .fold(f64::INFINITY, f64::min);
        if a.max(b) > 0. {
            sum += (b - a) / a.max(b);
        }
    }
    // Discourage spending a colour on fewer than 2% of a library.
    let tiny = counts.iter().filter(|&&count| count * 50 < n).count();
    sum / n as f64 - 0.02 * tiny as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separated_families_determine_the_cut() {
        for families in [3, 5, 8] {
            let rows: Vec<_> = (0..families * 8)
                .map(|i| vec![(i / 8) as f64 * 100. + (i % 8) as f64 * 0.01])
                .collect();
            let labels = select(&rows, 12);
            assert_eq!(labels, (0..rows.len()).map(|i| i / 8).collect::<Vec<_>>());
            assert_eq!(labels, select(&rows, 12));
        }
    }

    #[test]
    fn local_cuts_separate_related_subfamilies_within_the_budget() {
        let rows: Vec<_> = (0..3)
            .flat_map(|family| {
                (0..30).map(move |i| {
                    vec![family as f64 * 1000. + (i / 15) as f64 * 10. + (i % 15) as f64 * 0.01]
                })
            })
            .collect();
        let coarse = cut(&rows, 12, false);
        assert_eq!(coarse.iter().max(), Some(&2));
        for ceiling in [4, 6, 12, 24] {
            let labels = select(&rows, ceiling);
            assert_eq!(labels.iter().max().unwrap() + 1, ceiling.min(6));
            for block in labels.chunks(15) {
                assert!(block.iter().all(|&id| id == block[0]));
            }
        }
    }

    #[test]
    fn a_high_variance_child_can_be_subdivided_again() {
        let rows: Vec<_> = [0., 1., 100., 10000., 20000.]
            .into_iter()
            .flat_map(|x| vec![vec![x]; 32])
            .collect();
        let labels = select(&rows, 12);
        assert_eq!(labels.iter().max(), Some(&4));
        assert!(labels.chunks(32).all(|g| g.iter().all(|&id| id == g[0])));
        assert_eq!(select(&rows, 4).iter().max(), Some(&3));
    }

    #[test]
    fn duplicate_sounds_never_force_extra_groups() {
        assert!(select(&[], 12).is_empty());
        assert_eq!(select(&[vec![1.]], 12), [0]);
        assert_eq!(select(&vec![vec![1.]; 30], 12), vec![0; 30]);
        assert_eq!(
            select(&[vec![1.], vec![2.], vec![1.], vec![2.]], 12),
            [0, 1, 0, 1]
        );
    }

    #[test]
    fn silhouette_excludes_self_and_counts_singletons_as_zero() {
        let score = silhouette(&[0., 2., 10., 2., 0., 8., 10., 8., 0.], &[0, 0, 1], &[2, 1]);
        assert!((score - (0.8 + 0.75) / 3.).abs() < 1e-12);
    }
}
