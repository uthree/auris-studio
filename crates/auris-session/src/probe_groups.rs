//! Distance for aligned kit hits and sung notes. Missing observations are neutral.
use auris_dsp::timbre::{TimbreGroups, group_scaled_timbres};

pub(crate) fn group(
    rows: Vec<Vec<f64>>,
    weights: &[(f64, f64)],
) -> Result<TimbreGroups, &'static str> {
    let ceiling = rows.len().div_ceil(3).clamp(2, 24);
    group_scaled_timbres(scale(rows, weights)?, ceiling)
}

pub(crate) fn group_voices(
    rows: Vec<Vec<f64>>,
    weights: &[(f64, f64)],
) -> Result<TimbreGroups, &'static str> {
    // Small libraries never reach the second subdivision pass and have too
    // few neighbours for a reliable local scale.
    if rows.len() < 24 {
        return group(rows, weights);
    }
    let ceiling = rows.len().div_ceil(3).min(24);
    auris_dsp::timbre::group_scaled_by_density(scale(rows, weights)?, ceiling)
}

fn scale(mut rows: Vec<Vec<f64>>, weights: &[(f64, f64)]) -> Result<Vec<Vec<f64>>, &'static str> {
    if rows.iter().any(|r| r.len() != weights.len()) {
        return Err("inconsistent probe width");
    }
    for (i, &(weight, floor)) in weights.iter().enumerate() {
        let values = rows.iter().map(|r| r[i]).filter(|x| x.is_finite());
        let count = values.clone().count().max(1) as f64;
        let mean = values.clone().sum::<f64>() / count;
        let sd = (values.map(|x| (x - mean).powi(2)).sum::<f64>() / count)
            .sqrt()
            .max(floor);
        for row in &mut rows {
            row[i] = if row[i].is_finite() {
                ((row[i] - mean) / sd).clamp(-3., 3.) * weight.sqrt()
            } else {
                0.
            };
        }
    }
    Ok(rows)
}
