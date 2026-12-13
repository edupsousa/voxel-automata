//! Color-mapping and camera settings shared by `.caconf` files and the app.

use serde::{Deserialize, Serialize};

/// Color-mapping settings stored in configurations and used by the app. RGBA floats in `0..=1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaletteSettings {
    Discrete(Vec<(u16, [f32; 4])>),
    Gradient {
        min_state: u16,
        max_state: u16,
        stops: Vec<(f32, [f32; 4])>,
    },
}

/// Orbit-camera pose, stored in configurations.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraSettings {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualizationSettings {
    pub palette: PaletteSettings,
    pub camera: Option<CameraSettings>,
}

impl Default for VisualizationSettings {
    fn default() -> Self {
        Self {
            palette: PaletteSettings::Gradient {
                min_state: 1,
                max_state: 255,
                stops: vec![(0.0, [0.1, 0.4, 1.0, 1.0]), (1.0, [1.0, 0.3, 0.1, 1.0])],
            },
            camera: None,
        }
    }
}
