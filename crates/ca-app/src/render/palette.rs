//! State-to-RGBA translators (discrete and gradient).

use ca_core::settings::PaletteSettings;
use std::collections::HashMap;

pub type Rgba = [f32; 4];

/// Opaque color for states missing from a discrete palette.
pub const FALLBACK_COLOR: Rgba = [0.8, 0.8, 0.8, 1.0];

#[derive(Debug, Clone, PartialEq)]
pub enum ColorMappingStrategy {
    Discrete(HashMap<u8, Rgba>),
    Gradient {
        min_state: u8,
        max_state: u8,
        /// `(position in 0..=1, color)`, ascending by position.
        stops: Vec<(f32, Rgba)>,
    },
}

impl Default for ColorMappingStrategy {
    fn default() -> Self {
        Self::gradient(
            1,
            255,
            vec![(0.0, [0.1, 0.4, 1.0, 1.0]), (1.0, [1.0, 0.3, 0.1, 1.0])],
        )
    }
}

impl ColorMappingStrategy {
    /// Builds a gradient, sorting stops by position.
    pub fn gradient(min_state: u8, max_state: u8, mut stops: Vec<(f32, Rgba)>) -> Self {
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self::Gradient {
            min_state,
            max_state,
            stops,
        }
    }

    /// A state whose color has zero alpha is hidden: it is simulated but never drawn.
    pub fn is_visible(&self, state: u8) -> bool {
        self.color_for(state)[3] > 0.0
    }

    pub fn color_for(&self, state: u8) -> Rgba {
        match self {
            Self::Discrete(map) => map.get(&state).copied().unwrap_or(FALLBACK_COLOR),
            Self::Gradient {
                min_state,
                max_state,
                stops,
            } => {
                let span = f32::from(*max_state) - f32::from(*min_state);
                let t = if span > 0.0 {
                    ((f32::from(state) - f32::from(*min_state)) / span).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                sample_stops(stops, t)
            }
        }
    }
}

fn sample_stops(stops: &[(f32, Rgba)], t: f32) -> Rgba {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return FALLBACK_COLOR;
    };
    if t <= first.0 {
        return first.1;
    }
    if t >= last.0 {
        return last.1;
    }
    for pair in stops.windows(2) {
        let ((t0, c0), (t1, c1)) = (pair[0], pair[1]);
        if t <= t1 {
            let k = if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 };
            return std::array::from_fn(|i| c0[i] + (c1[i] - c0[i]) * k);
        }
    }
    last.1
}

impl From<&PaletteSettings> for ColorMappingStrategy {
    fn from(p: &PaletteSettings) -> Self {
        let to_state = |s: u16| u8::try_from(s).unwrap_or(u8::MAX);
        match p {
            PaletteSettings::Discrete(entries) => Self::Discrete(
                entries
                    .iter()
                    .filter_map(|&(s, c)| u8::try_from(s).ok().map(|s| (s, c)))
                    .collect(),
            ),
            PaletteSettings::Gradient {
                min_state,
                max_state,
                stops,
            } => Self::gradient(to_state(*min_state), to_state(*max_state), stops.clone()),
        }
    }
}

impl From<&ColorMappingStrategy> for PaletteSettings {
    fn from(s: &ColorMappingStrategy) -> Self {
        match s {
            ColorMappingStrategy::Discrete(map) => {
                let mut entries: Vec<_> = map.iter().map(|(&k, &c)| (u16::from(k), c)).collect();
                entries.sort_by_key(|e| e.0);
                PaletteSettings::Discrete(entries)
            }
            ColorMappingStrategy::Gradient {
                min_state,
                max_state,
                stops,
            } => PaletteSettings::Gradient {
                min_state: u16::from(*min_state),
                max_state: u16::from(*max_state),
                stops: stops.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
    const BLUE: Rgba = [0.0, 0.0, 1.0, 0.5];

    #[test]
    fn discrete_lookup_and_fallback() {
        let p = ColorMappingStrategy::Discrete(HashMap::from([(1, RED)]));
        assert_eq!(p.color_for(1), RED);
        assert_eq!(p.color_for(2), FALLBACK_COLOR);
        assert_eq!(FALLBACK_COLOR, [0.8, 0.8, 0.8, 1.0]);
    }

    #[test]
    fn gradient_interpolates_linearly_and_clamps() {
        let g = ColorMappingStrategy::gradient(10, 20, vec![(0.0, RED), (1.0, BLUE)]);
        assert_eq!(g.color_for(10), RED);
        assert_eq!(g.color_for(20), BLUE);
        assert_eq!(g.color_for(5), RED);
        assert_eq!(g.color_for(200), BLUE);
        assert_eq!(g.color_for(15), [0.5, 0.0, 0.5, 0.75]);
    }

    #[test]
    fn gradient_multi_stop_and_unsorted_input() {
        let g = ColorMappingStrategy::gradient(
            0,
            100,
            vec![(1.0, BLUE), (0.0, RED), (0.5, [0.0, 1.0, 0.0, 1.0])],
        );
        assert_eq!(g.color_for(50), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(g.color_for(25), [0.5, 0.5, 0.0, 1.0]);
    }

    #[test]
    fn gradient_degenerate_cases_do_not_panic() {
        let flat = ColorMappingStrategy::gradient(7, 7, vec![(0.0, RED), (1.0, BLUE)]);
        assert_eq!(flat.color_for(7), RED);
        let none = ColorMappingStrategy::gradient(0, 10, vec![]);
        assert_eq!(none.color_for(3), FALLBACK_COLOR);
        let one = ColorMappingStrategy::gradient(0, 10, vec![(0.3, RED)]);
        assert_eq!(one.color_for(9), RED);
        let inverted = ColorMappingStrategy::gradient(20, 10, vec![(0.0, RED), (1.0, BLUE)]);
        let _ = inverted.color_for(15);
    }

    #[test]
    fn settings_round_trip() {
        let g = ColorMappingStrategy::gradient(1, 9, vec![(0.0, RED), (1.0, BLUE)]);
        assert_eq!(ColorMappingStrategy::from(&PaletteSettings::from(&g)), g);
        let d = ColorMappingStrategy::Discrete(HashMap::from([(3, RED), (200, BLUE)]));
        assert_eq!(ColorMappingStrategy::from(&PaletteSettings::from(&d)), d);
    }

    #[test]
    fn zero_alpha_states_are_hidden() {
        let p = ColorMappingStrategy::Discrete(
            [(1, [1.0, 0.0, 0.0, 0.0]), (2, [0.0, 1.0, 0.0, 1.0])]
                .into_iter()
                .collect(),
        );
        assert!(!p.is_visible(1));
        assert!(p.is_visible(2));
        assert!(
            p.is_visible(3),
            "unlisted states keep the visible fallback color"
        );
    }
}
