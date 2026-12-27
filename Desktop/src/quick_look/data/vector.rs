//! Rasterize a bounded, self-contained SVG on the preview worker. No web view,
//! shell extension or document-supplied image, font or stylesheet loader.
use super::{Path, Picture, Read, art, fs};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EDGE: u32 = 1536;

fn local_fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        if let Some(root) = std::env::var_os("SystemRoot").filter(|p| Path::new(p).is_absolute()) {
            let fonts = Path::new(&root).join("Fonts");
            for name in [
                "segoeui.ttf",
                "segoeuib.ttf",
                "arial.ttf",
                "msyh.ttc",
                "msyhbd.ttc",
            ] {
                let _ = db.load_font_file(fonts.join(name));
            }
        }
        db.set_sans_serif_family("Segoe UI");
        Arc::new(db)
    })
    .clone()
}

fn simple_layers(group: &usvg::Group, remaining: u32) -> bool {
    let Some(depth) = remaining.checked_sub(u32::from(group.should_isolate())) else {
        return false;
    };
    group.children().iter().all(|node| match node {
        usvg::Node::Group(child) => simple_layers(child, depth),
        usvg::Node::Image(_) => false,
        _ => true,
    })
}

pub(super) fn render(path: &Path, extent: u32) -> Option<Picture> {
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    let doc = usvg::roxmltree::Document::parse_with_options(
        &text,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 12_000,
            ..Default::default()
        },
    )
    .ok()?;
    let mut needs_text = false;
    // Avoid recursive expansion of references, offscreen filters and embedded
    // content. An unsupported vector should show its file details, not a
    // misleading empty image.
    for node in doc.descendants().filter(|n| n.is_element()) {
        if node.ancestors().nth(48).is_some() {
            return None;
        }
        match node.tag_name().name() {
            "image" | "script" | "foreignObject" | "use" | "filter" | "pattern" | "mask"
            | "marker" | "animate" | "animateMotion" | "animateTransform" => return None,
            "text" => needs_text = true,
            _ => {}
        }
        if node
            .attributes()
            .any(|a| a.name() == "href" && !a.value().starts_with('#'))
        {
            return None;
        }
    }
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    if needs_text {
        options.fontdb = local_fonts();
        options.font_family = "Segoe UI".into();
    }
    let tree = usvg::Tree::from_xmltree(&doc, &options).ok()?;
    if tree.root().children().is_empty() || !simple_layers(tree.root(), 3) {
        return None;
    }
    let size = tree.size();
    let scale = extent.min(MAX_EDGE) as f32 / size.width().max(size.height());
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let width = (size.width() * scale).round().clamp(1., MAX_EDGE as f32) as u32;
    let height = (size.height() * scale).round().clamp(1., MAX_EDGE as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // A neutral transparency grid keeps both white and black marks visible.
    // tiny-skia pixels are already premultiplied.
    let cell = (width.max(height) / 48).max(4) as usize;
    let mut seen = false;
    for (i, pixel) in pixmap
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let a = u16::from(pixel[3]);
        seen |= a > 0;
        if a < 255 {
            let x = i % width as usize;
            let y = i / width as usize;
            let gray: u16 = if (x / cell + y / cell).is_multiple_of(2) {
                242
            } else {
                217
            };
            let bg = (gray * (255 - a) + 127) / 255;
            for channel in &mut pixel[..3] {
                *channel = channel.saturating_add(bg as u8);
            }
            pixel[3] = 255;
        }
    }
    if !seen {
        return None;
    }
    Some(art::from_rgba(image::RgbaImage::from_raw(
        width,
        height,
        pixmap.take(),
    )?))
}
