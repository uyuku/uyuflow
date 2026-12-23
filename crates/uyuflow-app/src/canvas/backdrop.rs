//! A picture below the network, such as a scanned plan or an aerial photo.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, ColorImage, Context, Mesh, Painter, Rect, Shape, TextureHandle, TextureId, TextureOptions, pos2};
use image::ImageEncoder;
use uyuflow_core::geometry::{BBox, Point2};
use uyuflow_core::project::Backdrop;

use super::view::View;
use crate::document::Document;
use crate::task::Task;

/// Longest side kept in memory. More pixels than a screen shows only cost memory.
const MAX_SIDE: u32 = 4096;

/// A picture file prepared for the screen and for exports.
pub struct Picture {
    image: Arc<ColorImage>,
    /// PNG or JPEG data for exported maps.
    encoded: Vec<u8>,
    /// Size of the file's picture; the one on the screen can be smaller.
    pub size: [u32; 2],
}

/// The picture file, or the file of that name beside the project when the project was moved.
pub fn locate(doc: &Document, file: &str) -> PathBuf {
    let path = PathBuf::from(file);
    if path.is_file() {
        return path;
    }
    // Paths written on Windows have to work elsewhere, too.
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    doc.base_dir().map(|d| d.join(name)).filter(|p| p.is_file()).unwrap_or(path)
}

pub fn load(path: &Path) -> Result<Picture, String> {
    let failed = |e: &dyn std::fmt::Display| format!("{} cannot be read: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| failed(&e))?;
    let format = image::guess_format(&bytes).map_err(|_| failed(&"not a PNG, JPEG or BMP picture"))?;
    let full = image::load_from_memory_with_format(&bytes, format).map_err(|e| failed(&e))?;
    let size = [full.width(), full.height()];
    let large = size[0].max(size[1]) > MAX_SIDE;
    let shown = if large { full.thumbnail(MAX_SIDE, MAX_SIDE) } else { full }.into_rgba8();
    let encoded = if large || format == image::ImageFormat::Bmp {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(shown.as_raw(), shown.width(), shown.height(), image::ExtendedColorType::Rgba8)
            .map_err(|e| failed(&e))?;
        out
    } else {
        bytes
    };
    let image = ColorImage::from_rgba_unmultiplied([shown.width() as usize, shown.height() as usize], shown.as_raw());
    Ok(Picture { image: image.into(), encoded, size })
}

/// Position stated by a world file (`.pgw`, `.jgw`, `.wld`, …) beside the picture.
pub fn world_file(path: &Path, size: [u32; 2]) -> Option<Result<BBox, String>> {
    let extension = path.extension()?.to_string_lossy().into_owned();
    let short: String = extension.chars().take(1).chain(extension.chars().last()).chain(['w']).collect();
    let candidates = [short.clone(), short.to_uppercase(), format!("{extension}w"), "wld".into(), "WLD".into()];
    let text = candidates.iter().find_map(|e| std::fs::read_to_string(path.with_extension(e)).ok())?;
    Some(extent_of(&text, size))
}

fn extent_of(text: &str, size: [u32; 2]) -> Result<BBox, String> {
    let v: Vec<f64> = text.split_whitespace().map_while(|t| t.replace(',', ".").parse().ok()).collect();
    let [a, d, b, e, c, f] = v[..] else { return Err("The world file beside the picture is damaged".into()) };
    if !v.iter().all(|v| v.is_finite()) || a <= 0.0 || e >= 0.0 {
        return Err("The world file beside the picture is damaged".into());
    }
    if (b / e).abs() > 1e-6 || (d / a).abs() > 1e-6 {
        return Err("The world file turns the picture; only pictures with north at the top can be shown".into());
    }
    // The file states the centre of the first pixel.
    let (left, top) = (c - a / 2.0, f - e / 2.0);
    Ok(BBox::new(left, top + e * f64::from(size[1]), left + a * f64::from(size[0]), top))
}

/// The backdrop of the open project on the screen.
#[derive(Default)]
pub struct BackdropLayer {
    file: Option<PathBuf>,
    loading: Option<Task<Result<Picture, String>>>,
    shown: Option<(TextureHandle, Picture)>,
    pub problem: Option<String>,
}

impl BackdropLayer {
    pub fn update(&mut self, ctx: &Context, doc: &Document) {
        let wanted = settings(doc).map(|b| locate(doc, &b.file));
        if wanted != self.file {
            *self = Self { file: wanted.clone(), ..Self::default() };
            self.loading = wanted.map(|f| Task::spawn(ctx, "Loading the backdrop", move |_| load(&f)));
        }
        if let Some(r) = self.loading.as_mut().and_then(Task::poll) {
            self.loading = None;
            match r.and_then(|r| r) {
                Ok(p) => {
                    let options = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
                    self.shown = Some((ctx.load_texture("backdrop", Arc::clone(&p.image), options), p));
                }
                Err(e) => self.problem = Some(e),
            }
        }
    }

    #[cfg(test)]
    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// Encoded picture behind a texture, for exports.
    pub fn encoded(&self, id: TextureId) -> Option<Vec<u8>> {
        self.shown.as_ref().filter(|(t, _)| t.id() == id).map(|(_, p)| p.encoded.clone())
    }

    pub fn paint(&self, painter: &Painter, view: &View, doc: &Document) {
        let (Some((texture, _)), Some(b)) = (&self.shown, settings(doc)) else { return };
        if !b.visible {
            return;
        }
        // Zoomed in far, the edges lie millions of points away: draw only the visible part.
        let (a, z) = (view.to_model(view.rect.left_bottom()), view.to_model(view.rect.right_top()));
        let e = &b.extent;
        let part = BBox::new(e.min_x.max(a.x), e.min_y.max(a.y), e.max_x.min(z.x), e.max_y.min(z.y));
        let (w, h) = (e.max_x - e.min_x, e.max_y - e.min_y);
        if part.min_x >= part.max_x || part.min_y >= part.max_y || w <= 0.0 || h <= 0.0 {
            return;
        }
        let u = |x: f64| ((x - e.min_x) / w) as f32;
        let v = |y: f64| ((e.max_y - y) / h) as f32;
        let mut mesh = Mesh::with_texture(texture.id());
        mesh.add_rect_with_uv(
            Rect::from_two_pos(
                view.to_screen(Point2::new(part.min_x, part.max_y)),
                view.to_screen(Point2::new(part.max_x, part.min_y)),
            ),
            Rect::from_min_max(pos2(u(part.min_x), v(part.max_y)), pos2(u(part.max_x), v(part.min_y))),
            Color32::WHITE.gamma_multiply(b.opacity.clamp(0.0, 1.0)),
        );
        painter.add(Shape::mesh(mesh));
    }
}

pub fn settings(doc: &Document) -> Option<&Backdrop> {
    doc.model().settings().backdrop.as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_files_state_the_centre_of_the_first_pixel() {
        let b = extent_of("0.5\n0\n0\n-0.5\n1000.25\n1999.75\n", [200, 100]).unwrap();
        assert_eq!(b, BBox::new(1000.0, 1950.0, 1100.0, 2000.0));
        assert!(extent_of("0,5 0 0 -0,5 1000 2000", [2, 2]).is_ok());
        assert!(extent_of("0.5 0.1 0.1 -0.5 0 0", [2, 2]).unwrap_err().contains("turns"));
        assert!(extent_of("0.5 0 0", [2, 2]).is_err());
        assert!(extent_of("0.5 0 0 0.5 0 0", [2, 2]).is_err());
    }

    #[test]
    fn pictures_are_reduced_and_errors_are_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Şehir planı.png");
        image::RgbaImage::from_pixel(5000, 20, image::Rgba([10, 20, 30, 255])).save(&path).unwrap();
        std::fs::write(dir.path().join("Şehir planı.pgw"), "2 0 0 -2 1 99").unwrap();
        let p = load(&path).unwrap();
        assert_eq!((p.size, p.image.resolution()[0]), ([5000, 20], 4096));
        assert_eq!(world_file(&path, p.size).unwrap().unwrap(), BBox::new(0.0, 60.0, 10_000.0, 100.0));
        let text = dir.path().join("a.png");
        std::fs::write(&text, "no picture").unwrap();
        assert!(load(&text).err().unwrap().contains("not a PNG"));
        assert!(load(&dir.path().join("none.png")).is_err());
    }
}
