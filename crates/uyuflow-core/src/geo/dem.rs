//! Elevations from local GeoTIFF terrain files. Only the blocks around requested points are
//! decoded, so country-sized files work.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

use super::crs::{Crs, GeoCoord};
use super::elevation::ElevationSource;
use crate::cancel::Job;
use crate::geometry::{BBox, Point2};
use crate::string_enum;
use crate::units::FT_TO_M;
use crate::util::parse_num;

string_enum! {
    /// Unit of elevations in a file.
    pub enum VerticalUnit { Metre = "m", Foot = "ft", UsSurveyFoot = "ftUS" }
}

impl VerticalUnit {
    pub const fn metres(self) -> f64 {
        match self {
            Self::Metre => 1.0,
            Self::Foot => FT_TO_M,
            Self::UsSurveyFoot => 1200.0 / 3937.0,
        }
    }

    const fn from_epsg(code: u32) -> Option<Self> {
        match code {
            9001 => Some(Self::Metre),
            9002 => Some(Self::Foot),
            9003 => Some(Self::UsSurveyFoot),
            _ => None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DemError {
    #[error("The terrain file cannot be opened: {0}.")]
    Io(#[from] std::io::Error),
    #[error("The terrain file cannot be read ({0}). Export it again as an uncompressed, LZW or Deflate GeoTIFF.")]
    Format(String),
    #[error("The file is a picture without map coordinates. Use a GeoTIFF with a pixel size and tie point.")]
    NotGeoreferenced,
    #[error("The file has {0} bands. Use a single-band elevation raster, not an aerial image or a shaded relief.")]
    Bands(usize),
    #[error("The file does not state its coordinate system. Choose it when opening the file.")]
    NoCrs,
    #[error(
        "The file uses EPSG:{0}, which is not supported. Reproject it to WGS 84 or UTM, or choose the matching system yourself."
    )]
    UnknownCrs(u32),
    #[error("The file is stored in blocks of {0} MB, which is too much to read. Save it again as a tiled GeoTIFF.")]
    BlockTooLarge(u64),
    #[error("Cancelled.")]
    Cancelled,
}

impl From<tiff::TiffError> for DemError {
    fn from(e: tiff::TiffError) -> Self {
        match e {
            tiff::TiffError::IoError(e) => Self::Io(e),
            e => Self::Format(e.to_string()),
        }
    }
}

/// Facts the user knows better than the file.
#[derive(Debug, Clone, Default)]
pub struct DemOptions {
    pub crs: Option<Crs>,
    pub vertical_unit: Option<VerticalUnit>,
    /// `true` = buildings and trees included, `false` = bare earth.
    pub surface_model: Option<bool>,
}

/// Why a point has no elevation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoValue {
    #[error("outside the terrain file")]
    Outside,
    #[error("no data in the terrain file")]
    Void,
}

/// Decoded blocks kept in memory.
const CACHE_BYTES: usize = 128 << 20;
const MAX_BLOCK_BYTES: u64 = 128 << 20;

struct Block {
    last_used: u64,
    width: u32,
    data: Vec<f32>,
}

pub struct Dem {
    decoder: Decoder<BufReader<File>>,
    pub crs: Crs,
    pub width: u32,
    pub height: u32,
    /// Extent in the file's own coordinate system.
    pub extent: BBox,
    pub source: ElevationSource,
    pub vertical_unit: VerticalUnit,
    /// Assumptions made while opening.
    pub notes: Vec<String>,
    /// Map coordinates to fractional (column, row) counted from cell centres: `[a, b, c, d, e, f]`
    /// with column = a·x + b·y + c and row = d·x + e·y + f.
    to_cell: [f64; 6],
    nodata: Option<f64>,
    scale: f64,
    offset: f64,
    block: (u32, u32),
    blocks: HashMap<u32, Block>,
    clock: u64,
    bytes: usize,
}

impl std::fmt::Debug for Dem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Dem({}, {} x {}, {:?})", self.source.name, self.width, self.height, self.crs)
    }
}

/// Inline values of the GeoKey directory.
fn geo_keys(dir: &[u16]) -> HashMap<u16, u16> {
    dir.as_chunks::<4>().0.iter().skip(1).filter(|k| k[1] == 0).map(|k| (k[0], k[3])).collect()
}

/// `(scale, offset, unit)` of the first band from GDAL's XML metadata.
fn gdal_metadata(xml: &str) -> (f64, f64, Option<String>) {
    use quick_xml::events::Event;
    let (mut scale, mut offset, mut unit) = (1.0, 0.0, None);
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut role = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let attr = |name: &str| {
                    e.attributes().flatten().find(|a| a.key.as_ref() == name).map(|a| a.value.into_owned())
                };
                let first_band = attr("sample").is_none_or(|s| s == "0");
                role = if first_band { attr("role").unwrap_or_default() } else { String::new() };
            }
            Ok(Event::Text(t)) => {
                let text = t.trim();
                match role.as_str() {
                    "scale" => scale = parse_num(text).filter(|s| *s != 0.0).unwrap_or(1.0),
                    "offset" => offset = parse_num(text).unwrap_or(0.0),
                    "unittype" => unit = Some(text.to_ascii_lowercase()),
                    _ => {}
                }
            }
            Ok(Event::End(_)) => role.clear(),
            Ok(Event::Eof) | Err(_) => return (scale, offset, unit),
            _ => {}
        }
    }
}

fn vertical_name(code: u16) -> String {
    match code {
        3855 => "EGM2008".into(),
        5773 => "EGM96".into(),
        5621 => "EVRF2007".into(),
        5703 | 6360 | 8228 => "NAVD88".into(),
        5775 => "Antalya".into(),
        c => format!("EPSG:{c}"),
    }
}

impl Dem {
    pub fn open(path: &Path, options: &DemOptions) -> Result<Self, DemError> {
        let mut limits = Limits::default();
        limits.decoding_buffer_size = MAX_BLOCK_BYTES as usize;
        // Offset tables of large files with many small blocks exceed the default of 1 MB.
        limits.ifd_value_size = 64 << 20;
        let mut d = Decoder::new(BufReader::new(File::open(path)?))?.with_limits(limits);
        let (width, height) = d.dimensions()?;
        let bands = d.find_tag_unsigned::<u16>(Tag::SamplesPerPixel)?.unwrap_or(1);
        if bands != 1 {
            return Err(DemError::Bands(usize::from(bands)));
        }
        let block = d.chunk_dimensions();
        let bits = u64::from(d.find_tag_unsigned::<u16>(Tag::BitsPerSample)?.unwrap_or(8));
        let block_bytes = u64::from(block.0) * u64::from(block.1.min(height)) * bits / 8;
        if width == 0 || height == 0 || block.0 == 0 || block.1 == 0 {
            return Err(DemError::Format("the image is empty".into()));
        }
        if block_bytes > MAX_BLOCK_BYTES {
            return Err(DemError::BlockTooLarge(block_bytes >> 20));
        }

        let mut floats = |t: Tag| -> Result<Option<Vec<f64>>, DemError> {
            Ok(d.find_tag(t)?.map(|v| v.into_f64_vec()).transpose()?)
        };
        let (matrix, pixel, tie) =
            (floats(Tag::ModelTransformationTag)?, floats(Tag::ModelPixelScaleTag)?, floats(Tag::ModelTiepointTag)?);
        // x = m0·col + m1·row + m2, y = m3·col + m4·row + m5, in raster space.
        let mut m = match (matrix.as_deref(), pixel.as_deref(), tie.as_deref()) {
            (Some([a, b, _, c, d, e, _, f, ..]), _, _) => [*a, *b, *c, *d, *e, *f],
            (_, Some([sx, sy, ..]), Some([i, j, _, x, y, _])) => [*sx, 0.0, x - i * sx, 0.0, -sy, y + j * sy],
            _ => return Err(DemError::NotGeoreferenced),
        };
        let det = m[0] * m[4] - m[1] * m[3];
        if !m.iter().all(|v| v.is_finite()) || det == 0.0 || !det.is_finite() {
            return Err(DemError::NotGeoreferenced);
        }

        let keys = d.find_tag(Tag::GeoKeyDirectoryTag)?.map(|v| v.into_u16_vec()).transpose()?.unwrap_or_default();
        let keys = geo_keys(&keys);
        let key = |k: u16| keys.get(&k).copied().filter(|v| *v != 0 && *v != 32_767);
        let mut notes = Vec::new();
        let crs = match (&options.crs, key(3072).or_else(|| key(2048).filter(|_| key(1024) != Some(1)))) {
            (Some(crs), _) => crs.clone(),
            (None, Some(code)) => Crs::from_epsg(u32::from(code)).ok_or(DemError::UnknownCrs(u32::from(code)))?,
            (None, None) => return Err(DemError::NoCrs),
        };
        let corner = |i: f64, j: f64| Point2::new(m[0] * i + m[1] * j + m[2], m[3] * i + m[4] * j + m[5]);
        // Raster space counts from cell corners, unless the file says that values belong to points.
        let half = if key(1025) == Some(2) { 0.5 } else { 0.0 };
        let (w, h) = (f64::from(width), f64::from(height));
        let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(i, j)| corner(i - half, j - half));
        let extent = BBox::from_points(corners).ok_or(DemError::NotGeoreferenced)?;
        let mid = corner((w / 2.0).floor(), (h / 2.0).floor());
        let step = |di: f64, dj: f64| {
            crs.distance_m(mid, Point2::new(mid.x + m[0] * di + m[1] * dj, mid.y + m[3] * di + m[4] * dj))
        };
        let resolution = step(1.0, 0.0).max(step(0.0, 1.0));
        // Shift the origin to the centre of the first cell, then invert.
        let shift = 0.5 - half;
        m[2] += (m[0] + m[1]) * shift;
        m[5] += (m[3] + m[4]) * shift;
        let to_cell = [
            m[4] / det,
            -m[1] / det,
            (m[1] * m[5] - m[4] * m[2]) / det,
            -m[3] / det,
            m[0] / det,
            (m[3] * m[2] - m[0] * m[5]) / det,
        ];

        let mut text = |t: Tag| d.find_tag(t).ok().flatten().and_then(|v| v.into_string().ok());
        let nodata = text(Tag::GdalNodata).and_then(|t| t.trim_matches(['\0', ' ']).parse::<f64>().ok());
        let (scale, offset, unit_name) = text(Tag::Unknown(42_112)).map_or((1.0, 0.0, None), |x| gdal_metadata(&x));
        let stated = key(4099).and_then(|c| VerticalUnit::from_epsg(u32::from(c))).or(match key(4096) {
            Some(6360) => Some(VerticalUnit::UsSurveyFoot),
            Some(8228) => Some(VerticalUnit::Foot),
            _ => None,
        });
        let named = unit_name.as_deref().and_then(|u| match u {
            "m" | "metre" | "meter" | "metres" | "meters" => Some(VerticalUnit::Metre),
            "ft" | "foot" | "feet" => Some(VerticalUnit::Foot),
            "us survey foot" | "ftus" | "us-ft" => Some(VerticalUnit::UsSurveyFoot),
            _ => None,
        });
        let vertical_unit = options.vertical_unit.or(stated).or(named).unwrap_or_else(|| {
            notes.push("The file does not state the unit of its elevations; metres are assumed.".into());
            VerticalUnit::Metre
        });
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let source = ElevationSource {
            id: "dem-file".into(),
            name,
            resolution_m: Some(resolution).filter(|r| r.is_finite() && *r > 0.0),
            vertical_reference: key(4096).map(vertical_name),
            surface_model: options.surface_model,
        };
        Ok(Self {
            decoder: d,
            crs,
            width,
            height,
            extent,
            source,
            vertical_unit,
            notes,
            to_cell,
            nodata,
            scale,
            offset,
            block,
            blocks: HashMap::new(),
            clock: 0,
            bytes: 0,
        })
    }

    /// Fractional column and row, from cell centres. `None` outside the file.
    fn locate(&self, at: GeoCoord) -> Option<(f64, f64)> {
        let c = &self.to_cell;
        let find = |lon: f64| {
            let p = self.crs.from_geo(GeoCoord::new(at.lat, lon));
            let (col, row) = (c[0] * p.x + c[1] * p.y + c[2], c[3] * p.x + c[4] * p.y + c[5]);
            let inside = |v: f64, n: u32| v >= -0.5 - 1e-6 && v <= f64::from(n) - 0.5 + 1e-6;
            (inside(col, self.width) && inside(row, self.height)).then_some((col, row))
        };
        // Some global files count longitudes from 0 to 360.
        find(at.lon).or_else(|| if self.crs.is_geographic() && at.lon < 0.0 { find(at.lon + 360.0) } else { None })
    }

    fn block_index(&self, col: u32, row: u32) -> u32 {
        row / self.block.1 * self.width.div_ceil(self.block.0) + col / self.block.0
    }

    /// Cell value in metres, NaN where the file has no data.
    fn cell(&mut self, col: u32, row: u32) -> Result<f64, DemError> {
        let index = self.block_index(col, row);
        self.clock += 1;
        if !self.blocks.contains_key(&index) {
            let data = self.decode(index)?;
            self.bytes += data.len() * 4;
            while self.bytes > CACHE_BYTES && !self.blocks.is_empty() {
                let oldest = self.blocks.iter().min_by_key(|(_, b)| b.last_used).map(|(k, _)| *k);
                self.bytes -= oldest.and_then(|k| self.blocks.remove(&k)).map_or(0, |b| b.data.len() * 4);
            }
            let width = self.decoder.chunk_data_dimensions(index).0;
            self.blocks.insert(index, Block { last_used: self.clock, width, data });
        }
        let Some(b) = self.blocks.get_mut(&index) else { return Ok(f64::NAN) };
        b.last_used = self.clock;
        let i = (row % self.block.1) as usize * b.width as usize + (col % self.block.0) as usize;
        Ok(b.data.get(i).copied().map_or(f64::NAN, f64::from))
    }

    fn decode(&mut self, index: u32) -> Result<Vec<f32>, DemError> {
        use DecodingResult as R;
        let factor = self.vertical_unit.metres();
        let (nodata, scale, offset) = (self.nodata, self.scale, self.offset);
        let to_metres = |v: f64| if Some(v) == nodata { f32::NAN } else { ((v * scale + offset) * factor) as f32 };
        macro_rules! convert {
            ($v:expr) => {
                $v.into_iter().map(|v| to_metres(f64::from(v))).collect()
            };
        }
        Ok(match self.decoder.read_chunk(index)? {
            // The no-data text has more digits than a 32-bit value can hold.
            R::F32(v) => {
                let nd = nodata.map(|n| n as f32);
                v.into_iter().map(|v| if Some(v) == nd { f32::NAN } else { to_metres(f64::from(v)) }).collect()
            }
            R::F16(v) => v.into_iter().map(|v| to_metres(v.to_f64())).collect(),
            R::F64(v) => convert!(v),
            R::U8(v) => convert!(v),
            R::I8(v) => convert!(v),
            R::U16(v) => convert!(v),
            R::I16(v) => convert!(v),
            R::U32(v) => convert!(v),
            R::I32(v) => convert!(v),
            R::U64(v) => v.into_iter().map(|v| to_metres(v as f64)).collect(),
            R::I64(v) => v.into_iter().map(|v| to_metres(v as f64)).collect(),
        })
    }

    /// Bilinear elevation in metres. Next to a gap, the remaining neighbours are used as long as
    /// the cell that contains the point has a value.
    pub fn sample(&mut self, at: GeoCoord) -> Result<Result<f64, NoValue>, DemError> {
        let Some((col, row)) = self.locate(at) else { return Ok(Err(NoValue::Outside)) };
        let (col, row) = (col.clamp(0.0, f64::from(self.width - 1)), row.clamp(0.0, f64::from(self.height - 1)));
        if self.cell(col.round() as u32, row.round() as u32)?.is_nan() {
            return Ok(Err(NoValue::Void));
        }
        let (c0, r0) = (col.floor(), row.floor());
        let (tx, ty) = (col - c0, row - r0);
        let (mut sum, mut weight) = (0.0, 0.0);
        for (dc, dr, w) in
            [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)]
        {
            if w > 0.0 {
                let v = self.cell(c0 as u32 + dc, r0 as u32 + dr)?;
                if !v.is_nan() {
                    sum += v * w;
                    weight += w;
                }
            }
        }
        Ok(if weight > 0.0 { Ok(sum / weight) } else { Err(NoValue::Void) })
    }

    /// Samples many points in file order, so that each block is decoded once.
    pub fn sample_all(&mut self, points: &[GeoCoord], job: &Job) -> Result<Vec<Result<f64, NoValue>>, DemError> {
        let mut order: Vec<(u32, usize)> = points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let clamp = |v: f64, n: u32| v.round().clamp(0.0, f64::from(n - 1)) as u32;
                (self.locate(*p).map_or(0, |(c, r)| self.block_index(clamp(c, self.width), clamp(r, self.height))), i)
            })
            .collect();
        order.sort_unstable();
        let mut out = vec![Err(NoValue::Outside); points.len()];
        for (n, (_, i)) in order.into_iter().enumerate() {
            if job.is_cancelled() {
                return Err(DemError::Cancelled);
            }
            out[i] = self.sample(points[i])?;
            job.set_progress((n + 1) as f64 / points.len() as f64);
        }
        Ok(out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;
    use tiff::encoder::colortype::{ColorType, Gray16, Gray32Float, Gray64Float, GrayI16, GrayI32, RGB8};
    use tiff::encoder::{Compression, TiffEncoder, TiffValue};

    pub(crate) struct Spec<'a> {
        pub size: (u32, u32),
        pub epsg: u16,
        /// Pixel size and map coordinates of the raster origin.
        pub geo: [f64; 4],
        pub point_raster: bool,
        pub rows_per_strip: u32,
        pub nodata: Option<&'a str>,
        pub extra_keys: Vec<[u16; 4]>,
        pub xml: Option<&'a str>,
    }

    impl Default for Spec<'_> {
        fn default() -> Self {
            Self {
                size: (4, 3),
                epsg: 32_636,
                geo: [10.0, 10.0, 500_000.0, 4_420_030.0],
                point_raster: false,
                rows_per_strip: 1,
                nodata: None,
                extra_keys: Vec::new(),
                xml: None,
            }
        }
    }

    fn tags<W: std::io::Write + std::io::Seek, K: tiff::encoder::TiffKind>(
        d: &mut tiff::encoder::DirectoryEncoder<'_, W, K>,
        s: &Spec<'_>,
    ) {
        let [sx, sy, x, y] = s.geo;
        d.write_tag(Tag::ModelPixelScaleTag, &[sx, sy, 0.0][..]).unwrap();
        d.write_tag(Tag::ModelTiepointTag, &[0.0, 0.0, 0.0, x, y, 0.0][..]).unwrap();
        let geographic = s.epsg == 4326;
        let mut keys = vec![
            [1024, 0, 1, if geographic { 2 } else { 1 }],
            [1025, 0, 1, if s.point_raster { 2 } else { 1 }],
            [if geographic { 2048 } else { 3072 }, 0, 1, s.epsg],
        ];
        keys.extend(&s.extra_keys);
        let mut dir = vec![1u16, 1, 0, keys.len() as u16];
        dir.extend(keys.iter().flatten());
        d.write_tag(Tag::GeoKeyDirectoryTag, &dir[..]).unwrap();
        if let Some(n) = s.nodata {
            d.write_tag(Tag::GdalNodata, n).unwrap();
        }
        if let Some(x) = s.xml {
            d.write_tag(Tag::Unknown(42_112), x).unwrap();
        }
    }

    pub(crate) fn write<C: ColorType>(
        name: &str,
        s: &Spec<'_>,
        data: &[C::Inner],
        c: Compression,
    ) -> (tempfile::TempDir, PathBuf)
    where
        [C::Inner]: TiffValue,
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let mut enc = TiffEncoder::new(File::create(&path).unwrap()).unwrap().with_compression(c);
        let mut img = enc.new_image::<C>(s.size.0, s.size.1).unwrap();
        img.rows_per_strip(s.rows_per_strip).unwrap();
        tags(img.encoder(), s);
        img.write_data(data).unwrap();
        (dir, path)
    }

    fn at(crs: &Crs, x: f64, y: f64) -> GeoCoord {
        crs.to_geo(Point2::new(x, y))
    }

    const UTM: Crs = Crs::Utm { zone: 36, north: true };

    /// Plane z = 100 + column + 10·row.
    fn plane(w: u32, h: u32) -> Vec<f64> {
        (0..h).flat_map(|r| (0..w).map(move |c| 100.0 + f64::from(c) + 10.0 * f64::from(r))).collect()
    }

    #[test]
    fn bilinear_sampling_in_every_number_format() {
        let z = plane(4, 3);
        let s = Spec { extra_keys: vec![[4096, 0, 1, 3855], [4099, 0, 1, 9001]], ..Spec::default() };
        let files = [
            write::<GrayI16>("a.tif", &s, &z.iter().map(|v| *v as i16).collect::<Vec<_>>(), Compression::Lzw),
            write::<Gray16>("b.tif", &s, &z.iter().map(|v| *v as u16).collect::<Vec<_>>(), Compression::Uncompressed),
            write::<GrayI32>("c.tif", &s, &z.iter().map(|v| *v as i32).collect::<Vec<_>>(), Compression::Packbits),
            write::<Gray32Float>(
                "d.tif",
                &s,
                &z.iter().map(|v| *v as f32).collect::<Vec<_>>(),
                Compression::Deflate(Default::default()),
            ),
            write::<Gray64Float>("Şehir.tif", &s, &z, Compression::Uncompressed),
        ];
        for (_dir, path) in &files {
            let mut d = Dem::open(path, &DemOptions::default()).unwrap();
            assert!(d.notes.is_empty() && d.crs == UTM, "{:?}", d.notes);
            assert_eq!(d.source.vertical_reference.as_deref(), Some("EGM2008"));
            assert!((d.source.resolution_m.unwrap() - 10.0).abs() < 1e-6);
            assert_eq!(d.extent, BBox::new(500_000.0, 4_420_000.0, 500_040.0, 4_420_030.0));
            // Cell (1, 0) has its centre at (500015, 4420025).
            for (x, y, z) in [(15.0, 25.0, 101.0), (20.0, 20.0, 106.5), (17.5, 8.0, 118.25), (0.5, 29.5, 100.0)] {
                let v = d.sample(at(&UTM, 500_000.0 + x, 4_420_000.0 + y)).unwrap().unwrap();
                assert!((v - z).abs() < 1e-3, "{path:?} ({x}, {y}): {v} != {z}");
            }
            assert_eq!(d.sample(at(&UTM, 500_041.0, 4_420_010.0)).unwrap(), Err(NoValue::Outside));
        }
    }

    #[test]
    fn point_rasters_are_shifted_by_half_a_cell() {
        let s = Spec { point_raster: true, ..Spec::default() };
        let (_dir, p) = write::<Gray64Float>("p.tif", &s, &plane(4, 3), Compression::Uncompressed);
        let mut d = Dem::open(&p, &DemOptions::default()).unwrap();
        assert!((d.sample(at(&UTM, 500_010.0, 4_420_020.0)).unwrap().unwrap() - 111.0).abs() < 1e-3);
        assert_eq!(d.extent.min_x, 499_995.0);
        assert_eq!(d.notes.len(), 1, "the assumed unit is reported");
    }

    #[test]
    fn gaps_are_not_blended_into_neighbours() {
        let mut z: Vec<f32> = plane(4, 3).iter().map(|v| *v as f32).collect();
        z[1] = -3.402_823_4e38;
        let s = Spec { nodata: Some("-3.4028234663852886e+38"), ..Spec::default() };
        let (_dir, p) = write::<Gray32Float>("n.tif", &s, &z, Compression::Uncompressed);
        let mut d = Dem::open(&p, &DemOptions::default()).unwrap();
        assert_eq!(d.sample(at(&UTM, 500_015.0, 4_420_025.0)).unwrap(), Err(NoValue::Void));
        // 4 m right of the first cell's centre: its right neighbour is a gap.
        assert!((d.sample(at(&UTM, 500_009.0, 4_420_025.0)).unwrap().unwrap() - 100.0).abs() < 1e-3);
    }

    #[test]
    fn units_scale_and_offset_are_applied() {
        let z: Vec<i16> = vec![1000; 12];
        let xml = r#"<GDALMetadata><Item name="S" sample="0" role="scale">0.1</Item><Item name="O" sample="0" role="offset">50</Item><Item name="U" sample="0" role="unittype">foot</Item></GDALMetadata>"#;
        let s = Spec { xml: Some(xml), ..Spec::default() };
        let (_dir, p) = write::<GrayI16>("s.tif", &s, &z, Compression::Uncompressed);
        let mut d = Dem::open(&p, &DemOptions::default()).unwrap();
        assert_eq!(d.vertical_unit, VerticalUnit::Foot);
        let q = at(&UTM, 500_020.0, 4_420_010.0);
        assert!((d.sample(q).unwrap().unwrap() - 150.0 * 0.3048).abs() < 1e-4);
        let o = DemOptions { vertical_unit: Some(VerticalUnit::Metre), ..DemOptions::default() };
        assert!((Dem::open(&p, &o).unwrap().sample(q).unwrap().unwrap() - 150.0).abs() < 1e-4);
    }

    /// Tiled file with partly filled edge tiles.
    fn write_tiled(size: (u32, u32), tile: u32) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiled.tif");
        let mut enc = TiffEncoder::new(File::create(&path).unwrap()).unwrap();
        let mut d = enc.image_directory().unwrap();
        let (mut offsets, mut counts) = (Vec::new(), Vec::new());
        for ty in 0..size.1.div_ceil(tile) {
            for tx in 0..size.0.div_ceil(tile) {
                let t: Vec<i16> = (0..tile * tile)
                    .map(|i| {
                        let (c, r) = (tx * tile + i % tile, ty * tile + i / tile);
                        if c < size.0 && r < size.1 { (c + 3 * r) as i16 } else { -1 }
                    })
                    .collect();
                offsets.push(d.write_data(&t[..]).unwrap() as u32);
                counts.push(tile * tile * 2);
            }
        }
        for (t, v) in
            [(Tag::ImageWidth, size.0), (Tag::ImageLength, size.1), (Tag::TileWidth, tile), (Tag::TileLength, tile)]
        {
            d.write_tag(t, v).unwrap();
        }
        for (t, v) in [
            (Tag::BitsPerSample, 16u16),
            (Tag::Compression, 1),
            (Tag::PhotometricInterpretation, 1),
            (Tag::SamplesPerPixel, 1),
            (Tag::SampleFormat, 2),
        ] {
            d.write_tag(t, v).unwrap();
        }
        d.write_tag(Tag::TileOffsets, &offsets[..]).unwrap();
        d.write_tag(Tag::TileByteCounts, &counts[..]).unwrap();
        tags(&mut d, &Spec { epsg: 4326, geo: [0.001, 0.001, 32.0, 40.0], ..Spec::default() });
        d.finish().unwrap();
        (dir, path)
    }

    #[test]
    fn only_the_needed_tiles_are_decoded() {
        let (_dir, p) = write_tiled((1000, 700), 64);
        let mut d = Dem::open(&p, &DemOptions::default()).unwrap();
        // Centre of column c, row r: 32 + (c + 0.5)/1000 and 40 - (r + 0.5)/1000 degrees.
        let q = |c: f64, r: f64| GeoCoord::new(40.0 - (r + 0.5) * 1e-3, 32.0 + (c + 0.5) * 1e-3);
        let pts = [q(999.0, 699.0), q(63.5, 63.5), q(10.0, 5.0), q(998.25, 100.0), q(1200.0, 5.0)];
        let v = d.sample_all(&pts, &Job::default()).unwrap();
        for (got, want) in v.iter().zip([999.0 + 2097.0, 254.0, 25.0, 998.25 + 300.0]) {
            assert!((got.unwrap() - want).abs() < 1e-3, "{got:?} != {want}");
        }
        assert_eq!(v[4], Err(NoValue::Outside));
        assert!(d.blocks.len() <= 7, "{} of 176 tiles", d.blocks.len());

        let job = Job::default();
        job.cancel();
        assert!(matches!(d.sample_all(&pts, &job), Err(DemError::Cancelled)));
    }

    #[test]
    fn unusable_files_are_explained() {
        let open = |p: &Path| Dem::open(p, &DemOptions::default()).unwrap_err();
        let s = Spec { epsg: 2154, ..Spec::default() };
        let (_d1, p) = write::<Gray64Float>("e.tif", &s, &plane(4, 3), Compression::Uncompressed);
        assert!(matches!(open(&p), DemError::UnknownCrs(2154)));
        let o = DemOptions { crs: Some(UTM), ..DemOptions::default() };
        assert!(Dem::open(&p, &o).is_ok());

        let (_d2, p) = write::<RGB8>("rgb.tif", &Spec::default(), &[7u8; 36], Compression::Uncompressed);
        assert!(matches!(open(&p), DemError::Bands(3)));

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.tif");
        TiffEncoder::new(File::create(&p).unwrap()).unwrap().write_image::<Gray16>(2, 2, &[1, 2, 3, 4]).unwrap();
        assert!(matches!(open(&p), DemError::NotGeoreferenced));
        let bytes = std::fs::read(&p).unwrap();
        for n in [0, 3, 9, bytes.len() / 2] {
            std::fs::write(&p, &bytes[..n]).unwrap();
            assert!(Dem::open(&p, &DemOptions::default()).is_err());
        }
        assert!(matches!(open(&dir.path().join("none.tif")), DemError::Io(_)));
    }

    #[test]
    fn truncated_data_is_an_error_not_a_value() {
        let s = Spec { size: (200, 200), rows_per_strip: 10, ..Spec::default() };
        // The encoder writes the directory last, so damage the offsets' target instead: a file cut
        // in the data area no longer has a directory and must fail while opening.
        let (_dir, p) = write::<Gray64Float>("t.tif", &s, &plane(200, 200), Compression::Lzw);
        let bytes = std::fs::read(&p).unwrap();
        std::fs::write(&p, &bytes[..bytes.len() / 3]).unwrap();
        assert!(Dem::open(&p, &DemOptions::default()).is_err());
        let mut broken = bytes.clone();
        broken[8..4000].fill(0xAA);
        std::fs::write(&p, &broken).unwrap();
        if let Ok(mut d) = Dem::open(&p, &DemOptions::default()) {
            assert!(d.sample(at(&UTM, 500_100.0, 4_420_028.0)).is_err());
        }
    }
}
