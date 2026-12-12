//! `.casnap` packaging.
//!
//! Layout: `b"CASNAP"` magic, `u16` LE format version, then a bincode body whose
//! cell buffer is zstd-compressed (little-endian bytes for `u16` cells).

use crate::grid::{BoundaryMode, GridDimensions};
use serde::{Deserialize, Serialize};

pub const MAGIC: &[u8; 6] = b"CASNAP";
pub const FORMAT_VERSION: u16 = 1;
const HEADER_LEN: usize = MAGIC.len() + 2;
const ZSTD_LEVEL: i32 = 3;
/// Upper bound on decoded cell bytes, so a hostile header cannot demand absurd memory.
pub(crate) const MAX_CELL_BYTES: usize = 1 << 30;

pub(crate) fn compress_bytes(raw: &[u8]) -> Result<Vec<u8>, SnapshotError> {
    Ok(zstd::bulk::compress(raw, ZSTD_LEVEL)?)
}

/// Decompresses exactly `expected` bytes, allocating only as data actually appears.
pub(crate) fn decompress_exact(
    compressed: &[u8],
    expected: usize,
) -> Result<Vec<u8>, SnapshotError> {
    use std::io::Read;
    if expected > MAX_CELL_BYTES {
        return Err(SnapshotError::LengthMismatch {
            expected: MAX_CELL_BYTES,
            actual: expected,
        });
    }
    let mut out = Vec::new();
    let mut decoder = zstd::stream::read::Decoder::new(compressed)?.take(expected as u64 + 1);
    decoder.read_to_end(&mut out)?;
    if out.len() != expected {
        return Err(SnapshotError::LengthMismatch {
            expected,
            actual: out.len(),
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellWidth {
    U8,
    U16,
}

impl CellWidth {
    pub fn bytes(self) -> usize {
        match self {
            CellWidth::U8 => 1,
            CellWidth::U16 => 2,
        }
    }
}

/// Cell buffer in its native width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cells {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

impl Cells {
    pub fn width(&self) -> CellWidth {
        match self {
            Cells::U8(_) => CellWidth::U8,
            Cells::U16(_) => CellWidth::U16,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Cells::U8(v) => v.len(),
            Cells::U16(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Color-mapping settings persisted with a snapshot. RGBA floats in `0..=1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaletteSettings {
    Discrete(Vec<(u16, [f32; 4])>),
    Gradient {
        min_state: u16,
        max_state: u16,
        stops: Vec<(f32, [f32; 4])>,
    },
}

/// Orbit-camera pose, restored with a snapshot.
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

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub dims: GridDimensions,
    pub boundary: BoundaryMode<u16>,
    pub cells: Cells,
    pub rule_script: Option<String>,
    pub visualization: VisualizationSettings,
}

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("not a recognized workbench file (bad magic)")]
    BadMagic,
    #[error("unsupported snapshot version {0} (this build reads {FORMAT_VERSION})")]
    UnsupportedVersion(u16),
    #[error("snapshot is truncated")]
    Truncated,
    #[error("invalid dimensions {0}x{1}x{2}")]
    InvalidDimensions(usize, usize, usize),
    #[error("cell data length mismatch (expected {expected} bytes, got {actual})")]
    LengthMismatch { expected: usize, actual: usize },
    #[error("snapshot cell count {actual} does not match dimensions (expected {expected})")]
    CellCountMismatch { expected: usize, actual: usize },
    #[error("decode error: {0}")]
    Decode(String),
    #[error("encode error: {0}")]
    Encode(String),
    #[error("compression error: {0}")]
    Compression(#[from] std::io::Error),
}

/// On-disk body (serialization form).
#[derive(Serialize, Deserialize)]
struct Body {
    width: u32,
    height: u32,
    depth: u32,
    cell_width: CellWidth,
    boundary: BoundaryMode<u16>,
    compressed_cells: Vec<u8>,
    rule_script: Option<String>,
    visualization: VisualizationSettings,
}

fn to_u32(v: usize) -> Result<u32, SnapshotError> {
    u32::try_from(v).map_err(|_| SnapshotError::InvalidDimensions(v, 0, 0))
}

impl Snapshot {
    pub fn to_bytes(&self) -> Result<Vec<u8>, SnapshotError> {
        let d = self.dims;
        let expected = d
            .checked_total_cells()
            .ok_or(SnapshotError::InvalidDimensions(d.width, d.height, d.depth))?;
        if expected != self.cells.len() {
            return Err(SnapshotError::CellCountMismatch {
                expected,
                actual: self.cells.len(),
            });
        }
        let raw: Vec<u8> = match &self.cells {
            Cells::U8(v) => v.clone(),
            Cells::U16(v) => v.iter().flat_map(|c| c.to_le_bytes()).collect(),
        };
        let body = Body {
            width: to_u32(d.width)?,
            height: to_u32(d.height)?,
            depth: to_u32(d.depth)?,
            cell_width: self.cells.width(),
            boundary: self.boundary,
            compressed_cells: compress_bytes(&raw)?,
            rule_script: self.rule_script.clone(),
            visualization: self.visualization.clone(),
        };
        let mut out = Vec::with_capacity(HEADER_LEN + body.compressed_cells.len() + 256);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        let encoded = bincode::serde::encode_to_vec(&body, bincode::config::standard())
            .map_err(|e| SnapshotError::Encode(e.to_string()))?;
        out.extend_from_slice(&encoded);
        Ok(out)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SnapshotError> {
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

        let dims = GridDimensions {
            width: body.width as usize,
            height: body.height as usize,
            depth: body.depth as usize,
        };
        let count = dims
            .checked_total_cells()
            .ok_or(SnapshotError::InvalidDimensions(
                dims.width,
                dims.height,
                dims.depth,
            ))?;
        let expected =
            count
                .checked_mul(body.cell_width.bytes())
                .ok_or(SnapshotError::InvalidDimensions(
                    dims.width,
                    dims.height,
                    dims.depth,
                ))?;
        let raw = decompress_exact(&body.compressed_cells, expected)?;
        let cells = match body.cell_width {
            CellWidth::U8 => Cells::U8(raw),
            CellWidth::U16 => Cells::U16(
                raw.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_le_bytes(c))
                    .collect(),
            ),
        };
        Ok(Snapshot {
            dims,
            boundary: body.boundary,
            cells,
            rule_script: body.rule_script,
            visualization: body.visualization,
        })
    }
}
