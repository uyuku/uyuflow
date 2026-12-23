//! Web map tiles behind the network, reprojected to the coordinate system of the project.

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::epaint::Vertex;
use egui::{Color32, ColorImage, Context, Mesh, Painter, Pos2, Shape, TextureHandle, TextureId, TextureOptions};
use uyuflow_core::geo::crs::{Crs, GeoCoord};
use uyuflow_core::geometry::Point2;

use super::view::View;

type TileId = (u8, u32, u32);
type Picture = (ColorImage, Vec<u8>);

enum Tile {
    Loading,
    /// `bytes` is the downloaded file, for exporting the map.
    Ready { texture: TextureHandle, bytes: Vec<u8>, used: u64 },
    /// Not asked for again before this time.
    Failed(Instant),
}

pub struct TileLayer {
    template: String,
    tiles: HashMap<TileId, Tile>,
    requests: Sender<TileId>,
    loaded: Receiver<(TileId, Result<Picture, String>)>,
    frame: u64,
    /// Last failure, shown on the map while tiles are missing.
    pub error: Option<String>,
}

const WORKERS: usize = 4;
const KEEP: usize = 400;
const MAX_ZOOM: u8 = 19;
const RETRY: Duration = Duration::from_secs(30);
/// A tile is a few dozen kilobytes; anything far larger is not a tile.
const MAX_BYTES: u64 = 4 << 20;

impl TileLayer {
    /// `cache` is a folder for downloaded tiles; `None` keeps them in memory only.
    pub fn new(ctx: &Context, template: &str, cache: Option<PathBuf>) -> Self {
        let (requests, rx) = channel::<TileId>();
        let (tx, loaded) = channel();
        let rx = Arc::new(Mutex::new(rx));
        let cache = cache.map(|c| c.join(format!("{:016x}", fnv(template))));
        for _ in 0..WORKERS {
            let (rx, tx, ctx) = (Arc::clone(&rx), tx.clone(), ctx.clone());
            let (template, cache) = (template.to_owned(), cache.clone());
            std::thread::spawn(move || {
                let agent: ureq::Agent = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(20)))
                    .user_agent(concat!("uyuflow/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .into();
                loop {
                    // Ends when the layer, and with it the sender, is dropped.
                    let Ok(id) = rx.lock().map_err(|_| ()).and_then(|r| r.recv().map_err(|_| ())) else { return };
                    let image = load(&agent, &template, cache.as_ref(), id);
                    if tx.send((id, image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { template: template.into(), tiles: HashMap::new(), requests, loaded, frame: 0, error: None }
    }

    pub fn template(&self) -> &str {
        &self.template
    }

    /// Encoded file behind a tile's texture.
    pub fn picture(&self, id: TextureId) -> Option<Vec<u8>> {
        self.tiles.values().find_map(|t| match t {
            Tile::Ready { texture, bytes, .. } if texture.id() == id => Some(bytes.clone()),
            _ => None,
        })
    }

    /// Takes over finished downloads and asks for the missing tiles of the view.
    pub fn update(&mut self, ctx: &Context, view: &View, crs: &Crs) {
        self.frame += 1;
        while let Ok((id, image)) = self.loaded.try_recv() {
            let tile = match image {
                Ok((image, bytes)) => {
                    self.error = None;
                    let options = TextureOptions::LINEAR;
                    let texture = ctx.load_texture(format!("tile {id:?}"), image, options);
                    Tile::Ready { texture, bytes, used: self.frame }
                }
                Err(e) => {
                    self.error = Some(e);
                    ctx.request_repaint_after(RETRY);
                    Tile::Failed(Instant::now() + RETRY)
                }
            };
            self.tiles.insert(id, tile);
        }
        let Some((zoom, wanted)) = visible_tiles(view, crs) else { return };
        for (x, y) in wanted {
            let id = (zoom, x, y);
            let missing = match self.tiles.get(&id) {
                None => true,
                Some(Tile::Failed(until)) => Instant::now() >= *until,
                _ => false,
            };
            if missing {
                self.request(id);
            }
            if let Some(Tile::Ready { used, .. }) = self.best(id).and_then(|b| self.tiles.get_mut(&b)) {
                *used = self.frame;
            }
        }
        if self.tiles.len() > KEEP {
            let limit = self.frame.saturating_sub(120);
            self.tiles.retain(|_, t| !matches!(t, Tile::Ready { used, .. } if *used < limit));
        }
    }

    /// The tile itself, or until it arrives the nearest coarser one that is there.
    fn best(&self, (zoom, x, y): TileId) -> Option<TileId> {
        let chain = (0..=5.min(zoom)).map(|k| (zoom - k, x >> k, y >> k));
        chain.into_iter().find(|t| matches!(self.tiles.get(t), Some(Tile::Ready { .. })))
    }

    pub fn paint(&self, painter: &Painter, view: &View, crs: &Crs, tint: Color32) {
        let Some((zoom, wanted)) = visible_tiles(view, crs) else { return };
        // Sorted by zoom: coarse tiles lie below fine ones.
        let drawn: BTreeSet<TileId> = wanted.into_iter().filter_map(|(x, y)| self.best((zoom, x, y))).collect();
        for id in drawn {
            if let Some(Tile::Ready { texture, .. }) = self.tiles.get(&id) {
                painter.add(Shape::mesh(tile_mesh(id, view, crs, texture, tint)));
            }
        }
    }

    fn request(&mut self, id: TileId) {
        // A send only fails when every worker has stopped; the tile then stays missing.
        if self.requests.send(id).is_ok() {
            self.tiles.insert(id, Tile::Loading);
        }
    }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn load(agent: &ureq::Agent, template: &str, cache: Option<&PathBuf>, (z, x, y): TileId) -> Result<Picture, String> {
    let file = cache.map(|c| c.join(format!("{z}/{x}/{y}")));
    if let Some(found) = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| Some((decode(&b).ok()?, b))) {
        return Ok(found);
    }
    let url = template
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
        .replace("{s}", ["a", "b", "c"][(x + y) as usize % 3]);
    // Error texts name no URL: a custom template may contain an access key.
    let mut response = agent.get(&url).call().map_err(|e| match e {
        ureq::Error::StatusCode(c) => format!("Map server answered with error {c}"),
        _ => "Map server cannot be reached".to_owned(),
    })?;
    let mut bytes = Vec::new();
    let body = response.body_mut().as_reader();
    body.take(MAX_BYTES).read_to_end(&mut bytes).map_err(|_| "Map tile download was interrupted".to_owned())?;
    let image = decode(&bytes)?;
    if let Some(f) = file {
        // The cache only saves downloads; a full disk must not break the map.
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, &bytes);
    }
    Ok((image, bytes))
}

fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    let image = image::load_from_memory(bytes).map_err(|_| "Map server sent something that is not an image".to_owned())?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    if size.iter().any(|s| *s == 0 || *s > 2048) {
        return Err("Map tile has an unusable size".into());
    }
    Ok(ColorImage::from_rgba_unmultiplied(size, &rgba))
}

/// Tile coordinates of a point, in tiles from the north-west corner.
fn tile_position(c: GeoCoord, zoom: u8) -> (f64, f64) {
    let n = f64::from(1u32 << zoom);
    let lat = c.lat.clamp(-85.0511, 85.0511).to_radians();
    ((c.lon + 180.0) / 360.0 * n, (1.0 - lat.tan().asinh() / std::f64::consts::PI) / 2.0 * n)
}

fn tile_corner(x: f64, y: f64, zoom: u8) -> GeoCoord {
    let n = f64::from(1u32 << zoom);
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    GeoCoord::new(lat, x / n * 360.0 - 180.0)
}

fn visible_tiles(view: &View, crs: &Crs) -> Option<(u8, Vec<(u32, u32)>)> {
    let r = view.rect;
    // Points along the edges too: a rotated system can bulge beyond its corners.
    let at = |fx: f32, fy: f32| crs.to_geo(view.to_model(Pos2::new(r.left() + fx * r.width(), r.top() + fy * r.height())));
    let samples: Vec<GeoCoord> =
        (0..=4).flat_map(|i| (0..=4).map(move |j| (i as f32 / 4.0, j as f32 / 4.0))).map(|(x, y)| at(x, y)).collect();
    if samples.iter().any(|c| !c.is_valid()) {
        return None;
    }
    let (mid, right) = (at(0.5, 0.5), at(0.5 + 1.0 / r.width().max(1.0), 0.5));
    let degrees_per_point = (right.lon - mid.lon).hypot((right.lat - mid.lat) / mid.lat.to_radians().cos().max(0.05));
    if degrees_per_point <= 0.0 {
        return None;
    }
    // Zoom at which a 256 pixel tile covers about 256 points.
    let zoom = (360.0 / (256.0 * degrees_per_point)).log2().round().clamp(0.0, f64::from(MAX_ZOOM)) as u8;
    let n = 1u32 << zoom;
    let pos: Vec<_> = samples.iter().map(|c| tile_position(*c, zoom)).collect();
    let span = |v: &dyn Fn(&(f64, f64)) -> f64| {
        let (lo, hi) = pos.iter().map(v).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        (lo.floor().max(0.0) as u32, (hi.floor().max(0.0) as u32).min(n - 1))
    };
    let ((x0, x1), (y0, y1)) = (span(&|p| p.0), span(&|p| p.1));
    let count = u64::from(x1.saturating_sub(x0) + 1) * u64::from(y1.saturating_sub(y0) + 1);
    if count > 300 {
        return None;
    }
    Some((zoom, (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).collect()))
}

fn tile_mesh((z, x, y): TileId, view: &View, crs: &Crs, texture: &TextureHandle, tint: Color32) -> Mesh {
    // Large tiles are bent by the projection, so they are drawn in pieces.
    let n: u32 = if z >= 13 { 1 } else { 6 };
    let mut mesh = Mesh::with_texture(texture.id());
    for j in 0..=n {
        for i in 0..=n {
            let (u, v) = (f64::from(i) / f64::from(n), f64::from(j) / f64::from(n));
            let p: Point2 = crs.from_geo(tile_corner(f64::from(x) + u, f64::from(y) + v, z));
            mesh.vertices.push(Vertex { pos: view.to_screen(p), uv: Pos2::new(u as f32, v as f32), color: tint });
        }
    }
    for j in 0..n {
        for i in 0..n {
            let a = j * (n + 1) + i;
            mesh.indices.extend([a, a + 1, a + n + 1, a + 1, a + n + 2, a + n + 1]);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use egui::{Rect, Vec2};

    use super::*;

    #[test]
    fn tile_numbers_match_the_published_scheme() {
        // Example of the OpenStreetMap wiki: 50.0° N 10.0° E at zoom 5 lies in tile 16/10.
        let (x, y) = tile_position(GeoCoord::new(50.0, 10.0), 5);
        assert_eq!((x as u32, y as u32), (16, 10));
        let c = tile_corner(x, y, 5);
        assert!((c.lat - 50.0).abs() < 1e-9 && (c.lon - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_town_needs_a_handful_of_tiles() {
        let crs = Crs::Utm { zone: 36, north: true };
        let mut view = View { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0)), ..Default::default() };
        view.center = crs.from_geo(GeoCoord::new(39.92, 32.85));
        view.scale = 0.2;
        let (zoom, tiles) = visible_tiles(&view, &crs).unwrap();
        assert!((13..=16).contains(&zoom), "{zoom}");
        assert!((12..=80).contains(&tiles.len()), "{}", tiles.len());
        // The tile below the centre of the view is among them.
        let (x, y) = tile_position(GeoCoord::new(39.92, 32.85), zoom);
        assert!(tiles.contains(&(x as u32, y as u32)));
        view.scale = 1e-9;
        assert!(visible_tiles(&view, &crs).is_none_or(|(_, t)| t.len() <= 300));
    }
}
