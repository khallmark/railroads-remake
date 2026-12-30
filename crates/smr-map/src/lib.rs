use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod scenario_coordinates;
pub use scenario_coordinates::{city_world_xy_single, city_xml_xy_single};

mod height;
pub use height::{filter_height_at, filter_heights_single};

#[derive(Clone, Debug)]
pub struct RgbPlane {
    pub side: u16,
    pub pixels: Vec<u8>,
}

impl RgbPlane {
    pub fn pixel(&self, x: u16, y: u16) -> Option<[u8; 3]> {
        if x >= self.side || y >= self.side {
            return None;
        }
        let offset = (usize::from(y) * usize::from(self.side) + usize::from(x)) * 3;
        self.pixels.get(offset..offset + 3)?.try_into().ok()
    }
}

#[derive(Clone, Debug)]
pub struct TerrainAtlas {
    pub width: u16,
    pub height: u16,
    pub descriptor: u8,
    pub source_sha256: String,
    pub size: u64,
    pub planes: Vec<RgbPlane>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaneInspection {
    pub index: usize,
    pub side: u16,
    pub rgb_sha256: String,
    pub extrema: [[u8; 2]; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasInspection {
    pub path: String,
    pub source_sha256: String,
    pub size: u64,
    pub width: u16,
    pub height: u16,
    pub descriptor: u8,
    pub rgb_sha256: String,
    pub planes: Vec<PlaneInspection>,
}

const FOOTER: &[u8; 26] = b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0";

/// Most scenario atlases start at the top. The Mac holiday map stores eight
/// planes bottom-up with the same TGA footer as the five-plane stamps.
pub fn decode_atlas(raw: &[u8]) -> Result<TerrainAtlas> {
    if raw.get(17) == Some(&0) {
        let atlas = decode_stacked_rgb(raw, 0, FOOTER)?;
        ensure!(atlas.planes.len() == 8, "Bottom-origin atlas must contain eight planes");
        return Ok(atlas);
    }
    decode_stacked_rgb(raw, 0x20, &[])
}

/// Decode the observed bottom-origin, five-plane terrain stamp variant.
/// Plane indexes refer to the canonical top-to-bottom image, not world axes.
pub fn decode_stamp(raw: &[u8]) -> Result<TerrainAtlas> {
    let stamp = decode_stacked_rgb(raw, 0, FOOTER)?;
    ensure!(raw[7] == 0, "Unsupported stamp colour-map depth");
    ensure!(stamp.planes.len() == 5, "Terrain stamp must contain five square planes");
    Ok(stamp)
}

fn decode_stacked_rgb(raw: &[u8], descriptor: u8, footer: &[u8]) -> Result<TerrainAtlas> {
    ensure!(raw.len() >= 18, "Truncated TGA header");
    ensure!(raw[0] == 0 && raw[1] == 0 && raw[2] == 2, "Unsupported TGA ID/colour-map/image variant");
    ensure!(raw[3..7] == [0, 0, 0, 0], "Unexpected unused TGA colour-map index/length");
    ensure!(raw[8..12] == [0, 0, 0, 0], "Unsupported TGA image origin");
    ensure!(raw[16] == 24 && raw[17] == descriptor, "Unsupported TGA depth/orientation");
    let width = u16::from_le_bytes([raw[12], raw[13]]);
    let height = u16::from_le_bytes([raw[14], raw[15]]);
    ensure!(width > 0 && height > 0 && height.is_multiple_of(width), "Terrain atlas must contain square planes");
    let pixel_end = usize::from(width)
        .checked_mul(usize::from(height))
        .and_then(|n| n.checked_mul(3))
        .and_then(|n| n.checked_add(18))
        .ok_or_else(|| anyhow::anyhow!("TGA pixel size overflow"))?;
    ensure!(pixel_end.checked_add(footer.len()) == Some(raw.len()), "Truncated TGA payload or unsupported trailing data");
    ensure!(&raw[pixel_end..] == footer, "Unsupported TGA trailing record");
    let plane_bytes = usize::from(width) * usize::from(width) * 3;
    let row_bytes = usize::from(width) * 3;
    let planes = (0..usize::from(height / width))
        .map(|plane| {
            let mut pixels = Vec::with_capacity(plane_bytes);
            for row in 0..usize::from(width) {
                let canonical_row = plane * usize::from(width) + row;
                let source_row = if descriptor == 0 { usize::from(height) - 1 - canonical_row } else { canonical_row };
                let offset = 18 + source_row * row_bytes;
                for pixel in raw[offset..offset + row_bytes].as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                }
            }
            RgbPlane { side: width, pixels }
        })
        .collect();
    Ok(TerrainAtlas {
        width,
        height,
        descriptor: raw[17],
        source_sha256: format!("{:x}", Sha256::digest(raw)),
        size: raw.len() as u64,
        planes,
    })
}

impl TerrainAtlas {
    pub fn inspect(&self, path: &str) -> AtlasInspection {
        let mut full_hash = Sha256::new();
        let planes = self
            .planes
            .iter()
            .enumerate()
            .map(|(index, plane)| {
                full_hash.update(&plane.pixels);
                let mut extrema = [[255, 0]; 3];
                for pixel in plane.pixels.as_chunks::<3>().0 {
                    for channel in 0..3 {
                        extrema[channel][0] = extrema[channel][0].min(pixel[channel]);
                        extrema[channel][1] = extrema[channel][1].max(pixel[channel]);
                    }
                }
                PlaneInspection { index, side: plane.side, rgb_sha256: format!("{:x}", Sha256::digest(&plane.pixels)), extrema }
            })
            .collect();
        AtlasInspection {
            path: path.replace('\\', "/"),
            source_sha256: self.source_sha256.clone(),
            size: self.size,
            width: self.width,
            height: self.height,
            descriptor: self.descriptor,
            rgb_sha256: format!("{:x}", full_hash.finalize()),
            planes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holiday_atlas_reads_bottom_up_and_requires_its_footer() {
        let mut raw = vec![0; 18];
        raw[2] = 2;
        raw[12] = 1;
        raw[14] = 8;
        raw[16] = 24;
        for row in (0..8).rev() {
            raw.extend([0, 0, row]);
        }
        assert!(decode_atlas(&raw).is_err());
        raw.extend_from_slice(FOOTER);
        let atlas = decode_atlas(&raw).unwrap();
        for (i, plane) in atlas.planes.iter().enumerate() {
            assert_eq!(plane.pixels, [i as u8, 0, 0]);
        }
        assert!(decode_stamp(&raw).is_err());
    }
}
