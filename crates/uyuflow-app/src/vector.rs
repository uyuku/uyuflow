//! Drawings as SVG, and SVG as pictures of any resolution.

use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use egui::epaint::{ClippedShape, ColorMode, PathStroke};
use egui::{
    Color32, ColorImage, Context, FontFamily, Mesh, Pos2, RawInput, Rect, Shape, Stroke, TextureId, Ui, Vec2,
};
use openbridge_egui::{Density, Scheme, Theme};
use resvg::{tiny_skia, usvg};

/// Encoded picture behind a texture.
pub type Images<'a> = &'a dyn Fn(TextureId) -> Option<Vec<u8>>;

/// Draws outside the window, in the palette for paper, and returns the SVG document.
pub fn draw(size: Vec2, images: Images<'_>, mut content: impl FnMut(&mut Ui)) -> String {
    let ctx = Context::default();
    openbridge_egui::theme::install(&ctx);
    Theme { scheme: Scheme::Bright, density: Density::Compact }.apply(&ctx);
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let mut shapes = Vec::new();
    // Fonts and sizes settle in the first pass.
    for _ in 0..2 {
        let input = RawInput { screen_rect: Some(rect), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| content(ui));
        out.textures_delta.clear();
        shapes = std::mem::take(&mut out.shapes);
    }
    svg(&shapes, rect, Scheme::Bright.palette().frame_primary, images)
}

fn color(c: Color32) -> String {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn paint(attribute: &str, c: Color32) -> String {
    match c.a() {
        0 => format!(" {attribute}=\"none\""),
        255 => format!(" {attribute}=\"{}\"", color(c)),
        a => format!(" {attribute}=\"{}\" {attribute}-opacity=\"{:.3}\"", color(c), f32::from(a) / 255.0),
    }
}

fn stroke(s: Stroke) -> String {
    if s.is_empty() { String::new() } else { format!("{} stroke-width=\"{:.2}\"", paint("stroke", s.color), s.width) }
}

fn path_stroke(s: &PathStroke) -> String {
    match &s.color {
        ColorMode::Solid(c) => stroke(Stroke::new(s.width, *c)),
        ColorMode::UV(_) => String::new(),
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn points(p: &[Pos2]) -> String {
    p.iter().fold(String::new(), |mut s, p| {
        _ = write!(s, "{:.2},{:.2} ", p.x, p.y);
        s
    })
}

/// SVG document of the shapes inside `rect`.
fn svg(shapes: &[ClippedShape], rect: Rect, background: Color32, images: Images<'_>) -> String {
    let (w, h) = (rect.width(), rect.height());
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         width=\"{w:.0}\" height=\"{h:.0}\" viewBox=\"{:.2} {:.2} {w:.2} {h:.2}\" font-family=\"Noto Sans, sans-serif\">\n\
         <rect x=\"{:.2}\" y=\"{:.2}\" width=\"100%\" height=\"100%\"{}/>\n",
        rect.left(), rect.top(), rect.left(), rect.top(), paint("fill", background),
    );
    let mut clip: Option<Rect> = None;
    let mut clips = 0;
    for s in shapes {
        let area = s.clip_rect.intersect(rect);
        if !area.is_positive() {
            continue;
        }
        if clip != Some(area) {
            if clip.is_some() {
                out += "</g>\n";
            }
            clips += 1;
            _ = writeln!(
                out,
                "<clipPath id=\"c{clips}\"><rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\"/></clipPath>\
                 <g clip-path=\"url(#c{clips})\">",
                area.left(), area.top(), area.width(), area.height(),
            );
            clip = Some(area);
        }
        let mut own = s.shape.clone();
        own.transform(s.transform_after_tessellation);
        shape(&mut out, &own, images);
    }
    if clip.is_some() {
        out += "</g>\n";
    }
    out + "</svg>\n"
}

fn shape(out: &mut String, s: &Shape, images: Images<'_>) {
    _ = match s {
        Shape::Noop | Shape::Callback(_) | Shape::Clear(_) | Shape::Band(_) => Ok(()),
        Shape::Vec(v) => {
            v.iter().for_each(|s| shape(out, s, images));
            Ok(())
        }
        Shape::Circle(c) => writeln!(
            out,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{:.2}\"{}{}/>",
            c.center.x, c.center.y, c.radius, paint("fill", c.fill), stroke(c.stroke)
        ),
        Shape::Ellipse(e) => writeln!(
            out,
            "<ellipse cx=\"{0:.2}\" cy=\"{1:.2}\" rx=\"{2:.2}\" ry=\"{3:.2}\" transform=\"rotate({4:.2} {0:.2} {1:.2})\"{5}{6}/>",
            e.center.x, e.center.y, e.radius.x, e.radius.y, e.angle.to_degrees(), paint("fill", e.fill), stroke(e.stroke)
        ),
        Shape::LineSegment { points: [a, b], stroke: s } => writeln!(
            out,
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\"{}/>",
            a.x, a.y, b.x, b.y, stroke(*s)
        ),
        Shape::Path(p) => {
            let tag = if p.closed { "polygon" } else { "polyline" };
            let (fill, line) = (paint("fill", p.fill), path_stroke(&p.stroke));
            writeln!(out, "<{tag} points=\"{}\"{fill}{line} stroke-linejoin=\"round\"/>", points(&p.points))
        }
        Shape::Rect(r) => writeln!(
            out,
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" rx=\"{}\"{}{}/>",
            r.rect.left(), r.rect.top(), r.rect.width(), r.rect.height(), r.corner_radius.nw, paint("fill", r.fill), stroke(r.stroke)
        ),
        Shape::QuadraticBezier(b) => {
            let [p, q, r] = b.points;
            let d = format!("M{:.2} {:.2}Q{:.2} {:.2} {:.2} {:.2}", p.x, p.y, q.x, q.y, r.x, r.y);
            writeln!(out, "<path d=\"{d}\"{}{}/>", paint("fill", b.fill), path_stroke(&b.stroke))
        }
        Shape::CubicBezier(b) => {
            let [p, q, r, t] = b.points;
            let d = format!("M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}", p.x, p.y, q.x, q.y, r.x, r.y, t.x, t.y);
            writeln!(out, "<path d=\"{d}\"{}{}/>", paint("fill", b.fill), path_stroke(&b.stroke))
        }
        Shape::Text(t) => {
            for row in &t.galley.rows {
                let Some(first) = row.row.glyphs.first() else { continue };
                let text: String = row.row.glyphs.iter().map(|g| g.chr).collect();
                if text.trim().is_empty() {
                    continue;
                }
                let format = t.galley.job.sections.first().map(|s| &s.format);
                let own = format.map(|f| f.color).filter(|c| *c != Color32::PLACEHOLDER);
                let c = t.override_text_color.or(own).unwrap_or(t.fallback_color).gamma_multiply(t.opacity_factor);
                let bold = format.is_some_and(|f| matches!(&f.font_id.family, FontFamily::Name(_)));
                let mono = format.is_some_and(|f| f.font_id.family == FontFamily::Monospace);
                let size = format.map_or(13.0, |f| f.font_id.size);
                // Rotated text turns around its own origin.
                let base = row.pos.to_vec2() + first.pos.to_vec2();
                let rotation = if t.angle == 0.0 {
                    String::new()
                } else {
                    format!(" transform=\"rotate({:.2} {:.2} {:.2})\"", t.angle.to_degrees(), t.pos.x, t.pos.y)
                };
                _ = writeln!(
                    out,
                    "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"{size:.1}\" xml:space=\"preserve\"{}{}{}{rotation}>{}</text>",
                    t.pos.x + base.x,
                    t.pos.y + base.y,
                    paint("fill", c),
                    if bold { " font-weight=\"600\"" } else { "" },
                    if mono { " font-family=\"monospace\"" } else { "" },
                    escape(&text),
                );
            }
            Ok(())
        }
        Shape::Mesh(m) => mesh(out, m, images),
    };
}

fn mesh(out: &mut String, m: &Mesh, images: Images<'_>) -> std::fmt::Result {
    if m.texture_id != TextureId::default() {
        // Pictures are drawn as one affine image. Three corners of the shown part tell where the whole would lie.
        let corner = |f: fn(&egui::epaint::Vertex) -> f32| m.vertices.iter().max_by(|a, b| f(a).total_cmp(&f(b)));
        let (Some(o), Some(x), Some(y), Some(bytes)) =
            (corner(|v| -v.uv.x - v.uv.y), corner(|v| v.uv.x - v.uv.y), corner(|v| v.uv.y - v.uv.x), images(m.texture_id))
        else {
            return Ok(());
        };
        let (du, dv) = (x.uv.x - o.uv.x, y.uv.y - o.uv.y);
        if du <= 0.0 || dv <= 0.0 {
            return Ok(());
        }
        let (x, y) = ((x.pos - o.pos) / du, (y.pos - o.pos) / dv);
        let o = o.pos - x * o.uv.x - y * o.uv.y;
        let mime = if bytes.starts_with(&[0xFF, 0xD8]) { "jpeg" } else { "png" };
        let opacity = m.vertices.first().map_or(1.0, |v| f32::from(v.color.a()) / 255.0);
        return writeln!(
            out,
            "<image width=\"1\" height=\"1\" preserveAspectRatio=\"none\" opacity=\"{opacity:.3}\" \
             transform=\"matrix({:.5} {:.5} {:.5} {:.5} {:.3} {:.3})\" xlink:href=\"data:image/{mime};base64,{}\"/>",
            x.x, x.y, y.x, y.y, o.x, o.y,
            BASE64_STANDARD.encode(&bytes),
        );
    }
    for t in m.indices.as_chunks::<3>().0 {
        let v = t.map(|i| m.vertices[i as usize]);
        // Flat triangles in the mean colour; exact for areas of one colour.
        let mean = |f: fn(&Color32) -> u8| (v.iter().map(|x| u32::from(f(&x.color))).sum::<u32>() / 3) as u8;
        let c = Color32::from_rgba_premultiplied(mean(Color32::r), mean(Color32::g), mean(Color32::b), mean(Color32::a));
        let corners = v.map(|x| x.pos);
        writeln!(out, "<polygon points=\"{}\"{} shape-rendering=\"crispEdges\"/>", points(&corners), paint("fill", c))?;
    }
    Ok(())
}

static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(openbridge_egui::theme::NOTO_SANS.to_vec());
    db.set_monospace_family("Noto Sans");
    db.set_sans_serif_family("Noto Sans");
    Arc::new(db)
});

/// With the fonts of the computer, for scripts that Noto Sans does not have. Slow to load, hence apart.
static ALL_FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::clone(&FONTS);
    db.load_system_fonts();
    Arc::new(db)
});

/// Latin, Greek and Cyrillic letters, punctuation, arrows and signs of mathematics.
fn is_common(c: char) -> bool {
    matches!(c as u32, 0..=0x52F | 0x1E00..=0x22FF)
}

/// Longest side of a picture; larger ones are scaled down.
const MAX_PIXELS: f32 = 12_000.0;

/// Draws an SVG document with `scale` pixels per unit.
pub fn rasterize(svg: &str, scale: f32) -> Result<ColorImage, String> {
    let fonts = if svg.chars().all(is_common) { &FONTS } else { &ALL_FONTS };
    let options = usvg::Options { fontdb: Arc::clone(fonts), ..Default::default() };
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = scale.min(MAX_PIXELS / size.width().max(size.height()));
    let (w, h) = ((size.width() * scale).ceil() as u32, (size.height() * scale).ceil() as u32);
    let mut map = tiny_skia::Pixmap::new(w, h).ok_or("The picture is too large")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());
    Ok(ColorImage::from_rgba_premultiplied([w as usize, h as usize], map.data()))
}

pub fn png(svg: &str, scale: f32) -> Result<Vec<u8>, String> {
    let image = rasterize(svg, scale)?;
    let rgba: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let mut out = std::io::Cursor::new(Vec::new());
    let [w, h] = image.resolution().map(|v| v as u32);
    image::write_buffer_with_format(&mut out, &rgba, w, h, image::ExtendedColorType::Rgba8, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// Encodes by the extension of the chosen file: `svg`, otherwise PNG at three times screen size.
pub fn encode(svg: String, path: &std::path::Path) -> Result<Vec<u8>, String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) { Ok(svg.into_bytes()) } else { png(&svg, 3.0) }
}

/// Opens the page in the web browser, which prints on every platform.
pub fn print(svg: &str, title: &str) -> Result<(), String> {
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{}</title><style>@page{{margin:10mm}}body{{margin:0}}\
         svg{{width:100%;height:auto;max-height:95vh}}</style><body onload=\"print()\">{svg}",
        escape(title)
    );
    let file = std::env::temp_dir().join(format!("uyuflow-print-{}.html", std::process::id()));
    std::fs::write(&file, page).map_err(|e| e.to_string())?;
    open_with_system(&file)
}

pub fn open_with_system(path: &std::path::Path) -> Result<(), String> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(path).spawn().map(drop).map_err(|e| format!("{program}: {e}"))
}

#[cfg(test)]
mod tests {
    use egui::epaint::CircleShape;

    use super::*;

    #[test]
    fn shapes_become_a_picture_in_the_right_place() {
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), egui::vec2(40.0, 20.0));
        let circle = CircleShape::filled(Pos2::new(110.0, 60.0), 5.0, Color32::from_rgb(255, 0, 0));
        let shapes = [ClippedShape::new(rect, circle)];
        let doc = svg(&shapes, rect, Color32::WHITE, &|_| None);
        let image = rasterize(&doc, 2.0).unwrap();
        assert_eq!(image.resolution(), [80, 40]);
        assert_eq!(image[(20, 20)], Color32::from_rgb(255, 0, 0));
        assert_eq!(image[(60, 20)], Color32::WHITE);
        assert!(png(&doc, 1.0).unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn text_is_escaped_and_drawn() {
        assert_eq!(escape("a<b & \"ç\""), "a&lt;b &amp; &quot;ç&quot;");
        let doc = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"60\" height=\"30\" font-family=\"Noto Sans\">\
                   <text x=\"2\" y=\"22\" font-size=\"20\">Şğı</text></svg>";
        let dark = rasterize(doc, 1.0).unwrap().pixels().iter().filter(|c| c.a() > 128).count();
        assert!(dark > 60, "{dark}");
        // Every Windows has a font for this; other systems may not.
        #[cfg(windows)]
        {
            let water = rasterize(&doc.replace("Şğı", "水"), 1.0).unwrap();
            assert!(water.pixels().iter().filter(|c| c.a() > 128).count() > 40);
        }
    }
}
