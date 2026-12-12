//! `.caconf` workbench configuration: everything needed to reproduce a session setup
//! (rule, lattice, seeding, speed, colors, camera, view) plus the initial (t = 0) state.
//!
//! Unlike a snapshot, which captures the *current* generation, a configuration captures how
//! the experiment is *set up*; loading one resets the simulation to its initial state.
//!
//! Layout: `b"CACONF"` magic, `u16` LE version, bincode body, zstd-compressed initial cells.

use crate::grid::{BoundaryMode, GridDimensions};
use crate::seed::SeedParams;
use crate::snapshot::{
    CameraSettings, PaletteSettings, SnapshotError, compress_bytes, decompress_exact,
};
use serde::{Deserialize, Serialize};

pub const MAGIC: &[u8; 6] = b"CACONF";
pub const FORMAT_VERSION: u16 = 1;
const HEADER_LEN: usize = MAGIC.len() + 2;

pub type ConfigError = SnapshotError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkbenchConfig {
    pub dims: GridDimensions,
    pub boundary: BoundaryMode<u8>,
    pub rule_script: String,
    pub seed: SeedParams,
    pub tps: f32,
    /// Run as fast as possible instead of at `tps`.
    pub uncapped: bool,
    pub palette: PaletteSettings,
    pub camera: Option<CameraSettings>,
    /// Inclusive slice-isolation bounds per axis.
    pub clip_min: [u32; 3],
    pub clip_max: [u32; 3],
    pub show_ghosts: bool,
    pub show_bounding_box: bool,
    /// State at t = 0, `dims.total_cells()` bytes. Stored compressed on disk.
    #[serde(skip)]
    pub initial_cells: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Body {
    settings: WorkbenchConfig,
    compressed_initial: Vec<u8>,
}

impl WorkbenchConfig {
    pub fn to_bytes(&self) -> Result<Vec<u8>, ConfigError> {
        let d = self.dims;
        let expected = d
            .checked_total_cells()
            .ok_or(SnapshotError::InvalidDimensions(d.width, d.height, d.depth))?;
        if self.initial_cells.len() != expected {
            return Err(SnapshotError::CellCountMismatch {
                expected,
                actual: self.initial_cells.len(),
            });
        }
        let body = Body {
            settings: self.clone(),
            compressed_initial: compress_bytes(&self.initial_cells)?,
        };
        let encoded = bincode::serde::encode_to_vec(&body, bincode::config::standard())
            .map_err(|e| SnapshotError::Encode(e.to_string()))?;
        let mut out = Vec::with_capacity(HEADER_LEN + encoded.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&encoded);
        Ok(out)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ConfigError> {
        if bytes.len() < MAGIC.len() {
            return Err(SnapshotError::Truncated);
        }
        if &bytes[..MAGIC.len()] != MAGIC {
            return Err(SnapshotError::BadMagic);
        }
        let ver = bytes
            .get(MAGIC.len()..HEADER_LEN)
            .ok_or(SnapshotError::Truncated)?;
        let version = u16::from_le_bytes([ver[0], ver[1]]);
        if version != FORMAT_VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        let (body, _): (Body, usize) =
            bincode::serde::decode_from_slice(&bytes[HEADER_LEN..], bincode::config::standard())
                .map_err(|e| SnapshotError::Decode(e.to_string()))?;
        let mut cfg = body.settings;
        let d = cfg.dims;
        let count = d
            .checked_total_cells()
            .ok_or(SnapshotError::InvalidDimensions(d.width, d.height, d.depth))?;
        cfg.initial_cells = decompress_exact(&body.compressed_initial, count)?;
        Ok(cfg)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::seed::{SeedShape, generate};

    fn sample() -> WorkbenchConfig {
        let dims = GridDimensions {
            width: 9,
            height: 7,
            depth: 5,
        };
        let seed = SeedParams {
            shape: SeedShape::Sphere,
            radius: 3.5,
            ..SeedParams::default()
        };
        WorkbenchConfig {
            dims,
            boundary: BoundaryMode::Bounded { border_state: 2 },
            rule_script: "fn step(ctx) { 0 }".into(),
            initial_cells: generate(dims, seed.kind(), 4),
            seed,
            tps: 12.5,
            uncapped: true,
            palette: PaletteSettings::Discrete(vec![(1, [1.0, 0.0, 0.0, 1.0])]),
            camera: Some(CameraSettings {
                target: [1.0, 2.0, 3.0],
                yaw: 0.5,
                pitch: -0.25,
                distance: 77.0,
            }),
            clip_min: [1, 0, 2],
            clip_max: [8, 6, 4],
            show_ghosts: true,
            show_bounding_box: false,
        }
    }

    #[test]
    fn round_trip_preserves_everything_including_initial_state() {
        let cfg = sample();
        assert!(cfg.initial_cells.iter().any(|&c| c != 0));
        let back = WorkbenchConfig::from_bytes(&cfg.to_bytes().unwrap()).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn rejects_foreign_truncated_and_inconsistent_files() {
        let bytes = sample().to_bytes().unwrap();
        assert!(matches!(
            WorkbenchConfig::from_bytes(b"CASNAP\x01\x00"),
            Err(SnapshotError::BadMagic)
        ));
        assert!(matches!(
            WorkbenchConfig::from_bytes(b"CA"),
            Err(SnapshotError::Truncated)
        ));
        let mut v = bytes.clone();
        v[6] = 9;
        assert!(matches!(
            WorkbenchConfig::from_bytes(&v),
            Err(SnapshotError::UnsupportedVersion(9))
        ));
        assert!(WorkbenchConfig::from_bytes(&bytes[..bytes.len() / 2]).is_err());

        let mut bad = sample();
        bad.initial_cells.pop();
        assert!(matches!(
            bad.to_bytes(),
            Err(SnapshotError::CellCountMismatch { .. })
        ));
    }

    #[test]
    fn snapshots_and_configs_are_not_interchangeable() {
        use crate::snapshot::Snapshot;
        let cfg_bytes = sample().to_bytes().unwrap();
        assert!(matches!(
            Snapshot::from_bytes(&cfg_bytes),
            Err(SnapshotError::BadMagic)
        ));
    }
}
