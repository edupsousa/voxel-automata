//! Reference rules shipped with the workbench (sources live in `assets/presets/`).

#[derive(Debug, Clone, Copy)]
pub struct Preset {
    pub name: &'static str,
    pub source: &'static str,
}

pub const LIFE_2D: Preset = Preset {
    name: "Life 2D (B3/S23)",
    source: include_str!("../../../assets/presets/life2d_b3s23.rhai"),
};
pub const LIFE_3D_5766: Preset = Preset {
    name: "Life 3D 5766",
    source: include_str!("../../../assets/presets/life3d_5766.rhai"),
};
pub const LIFE_3D_4555: Preset = Preset {
    name: "Life 3D 4555",
    source: include_str!("../../../assets/presets/life3d_4555.rhai"),
};

pub const ALL: &[Preset] = &[LIFE_2D, LIFE_3D_5766, LIFE_3D_4555];
