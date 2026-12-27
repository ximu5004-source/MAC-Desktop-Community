use super::{Content, KeyDownEvent, Keystroke, Path, data, fs, plain_space};
use std::io::Write as _;

pub(crate) fn fixture_pdf(path: &Path) {
    // A real two-page document, with different page sizes and vector content.
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let streams = [
        "0.05 0.36 0.95 rg 20 40 230 100 re f",
        "0.04 0.69 0.39 rg 24 60 180 210 re f",
    ];
    let mut offsets = vec![];
    for (n, content) in [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 320 200] /Resources <<>> /Contents 5 0 R >>"
            .to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 340] /Resources <<>> /Contents 6 0 R >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            streams[0].len(),
            streams[0]
        ),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            streams[1].len(),
            streams[1]
        ),
    ]
    .iter()
    .enumerate()
    {
        offsets.push(bytes.len());
        writeln!(bytes, "{} 0 obj\n{content}\nendobj", n + 1).unwrap();
    }
    let xref = bytes.len();
    writeln!(bytes, "xref\n0 7\n0000000000 65535 f ").unwrap();
    for at in offsets {
        writeln!(bytes, "{at:010} 00000 n ").unwrap();
    }
    writeln!(
        bytes,
        "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    fs::write(path, bytes).unwrap();
}

pub(crate) const POSTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="720" height="420" viewBox="0 0 720 420">
<defs><linearGradient id="ink" x2="95%" y2="100%">
<stop stop-color="#facda9"/><stop offset=".43" stop-color="#ff7256"/><stop offset="1" stop-color="#a41b63"/>
</linearGradient></defs>
<rect width="720" height="420" fill="#141f35"/>
<circle cx="430" cy="171" r="149" fill="url(#ink)"/>
<path d="M0 313 247 214 430 332 720 179 V420 H0Z" fill="#324e69"/>
<path d="M0 380 302 286 408 328 573 292 720 330 V420 H0Z" fill="#0b152b"/>
<text x="43" y="74" fill="#ffffff" font-size="31" font-weight="bold">暮色 · DUSK</text>
<text x="44" y="102" fill="#d0d9eb" font-size="13" letter-spacing="2">N° 07   /   LANDSCAPES</text></svg>"##;

#[test]
fn quicklook_vector_and_index_are_read_only_and_bound_resources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("暮色.SVG");
    fs::write(&path, POSTER).unwrap();
    let Content::Image(image) = data::load(&path, 0).content else {
        panic!("static SVG did not render");
    };
    let size = image.size(0);
    assert_eq!((size.width.0, size.height.0), (1536, 896));
    let thumb = data::thumbnail(&path).unwrap().size(0);
    assert_eq!((thumb.width.0, thumb.height.0), (192, 112));
    assert_eq!(fs::read_to_string(&path).unwrap(), POSTER);
    for xml in [
        POSTER.replace("<defs>", r#"<image href="other.jpg"/><defs>"#),
        POSTER.replace("<defs>", "<script/><defs>"),
        format!("<!DOCTYPE svg [<!ENTITY marker 'x'>]>{POSTER}"),
        POSTER.replace(
            "<defs>",
            &format!("{}{}<defs>", "<g>".repeat(55), "</g>".repeat(55)),
        ),
        " ".repeat(2 * 1024 * 1024 + 1),
    ] {
        fs::write(&path, xml).unwrap();
        assert!(matches!(data::load(&path, 0).content, Content::Info(_)));
        assert!(data::thumbnail(&path).is_none());
    }
}

#[test]
fn quicklook_reads_pdf_compatible_artboards_and_skips_native_illustrator() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("画板.AI");
    fixture_pdf(&path);
    let before = fs::read(&path).unwrap();
    for page in 0..2 {
        let view = data::load(&path, page);
        assert_eq!(view.pages, 2);
        assert!(view.detail.contains("Illustrator"));
        assert!(matches!(view.content, Content::Image(_)));
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::write(&path, "%!PS-Adobe-3.0\n%%EOF").unwrap();
    assert!(matches!(data::load(&path, 0).content, Content::Info(_)));
}

#[test]
fn quicklook_reads_legacy_chinese_only_for_known_text_files() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = [0xd6, 0xd0, 0xce, 0xc4, b'\r', b'\n', b'1'];
    let path = dir.path().join("说明.txt");
    fs::write(&path, bytes).unwrap();
    assert!(matches!(data::load(&path,0).content,Content::Text(s) if s == "中文\n1"));
    let binary = dir.path().join("binary.dat");
    fs::write(&binary, bytes).unwrap();
    assert!(matches!(data::load(&binary, 0).content, Content::Info(_)));
    fs::write(&path, [0xd6, 0xd0, 0, 0x01]).unwrap();
    assert!(matches!(data::load(&path, 0).content, Content::Info(_)));
    let mut long = vec![b'A'; 65_535];
    long.extend_from_slice(&bytes);
    fs::write(&path, long).unwrap();
    assert!(
        matches!(data::load(&path,0).content,Content::Text(s) if s.ends_with("仅预览开头部分") && !s.contains('�'))
    );
}

#[test]
fn quicklook_plain_space_only() {
    let mut e = KeyDownEvent {
        keystroke: Keystroke::parse("space").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    assert!(plain_space(&e));
    e.is_held = true;
    assert!(!plain_space(&e));
    e.is_held = false;
    for key in [
        "ctrl-space",
        "shift-space",
        "alt-space",
        "left",
        "escape",
        "enter",
    ] {
        e.keystroke = Keystroke::parse(key).unwrap();
        assert!(!plain_space(&e));
    }
}

#[test]
fn quicklook_reads_without_launching_or_changing_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("小说.md");
    let text = "你好，快速查看\n".repeat(9000);
    fs::write(&path, &text).unwrap();
    let Content::Text(shown) = data::load(&path, 0).content else {
        panic!("UTF-8")
    };
    assert!(shown.ends_with("仅预览开头部分"));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    fs::write(&path, [0xff, 0xfe, 0x2d, 0x4e]).unwrap();
    assert!(matches!(data::load(&path,0).content,Content::Text(s) if s == "中"));
    fs::write(&path, [1, 0, 2, 0]).unwrap();
    assert!(matches!(data::load(&path, 0).content, Content::Info(_)));
    let sub = dir.path().join("one");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("child"), "not listed").unwrap();
    assert!(
        matches!(data::load(dir.path(),0).content,Content::Folder(c) if c.len()==2 && c[0].folder)
    );
    let exe = dir.path().join("never.exe");
    fs::write(&exe, "@echo off").unwrap();
    assert!(matches!(data::load(&exe, 0).content, Content::Info(_)));
    assert!(matches!(
        data::load(&dir.path().join("missing"), 0).content,
        Content::Info(_)
    ));
    let pic = dir.path().join("small.png");
    image::RgbaImage::new(45, 32).save(&pic).unwrap();
    assert!(matches!(data::load(&pic, 0).content, Content::Image(_)));
    let doc = dir.path().join("pages.pdf");
    fixture_pdf(&doc);
    for page in 0..2 {
        let view = data::load(&doc, page);
        assert_eq!(view.pages, 2, "{}", view.detail);
        assert!(matches!(view.content, Content::Image(_)));
    }
    assert!(matches!(data::load(&doc, 4).content, Content::Info(_)));
}
