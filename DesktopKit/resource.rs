//! Build script shared by the two companion executables. Render every size
//! from the same vector source rather than enlarging a small taskbar image.
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree},
};
use std::{env, fs, path::PathBuf};

fn ico(svg: &[u8]) -> Vec<u8> {
    const SIZES: [u32; 11] = [16, 20, 24, 32, 40, 48, 64, 80, 96, 128, 256];
    let tree = Tree::from_data(svg, &Options::default()).expect("valid icon");
    let mut directory = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut payload = Vec::new();
    for n in SIZES {
        let mut pixels = Pixmap::new(n, n).unwrap();
        let ratio = n as f32 / tree.size().width().max(tree.size().height());
        resvg::render(
            &tree,
            Transform::from_scale(ratio, ratio),
            &mut pixels.as_mut(),
        );
        let bytes = pixels.encode_png().unwrap();
        let start = 6 + 16 * SIZES.len() + payload.len();
        directory.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        directory.extend((bytes.len() as u32).to_le_bytes());
        directory.extend((start as u32).to_le_bytes());
        payload.extend(bytes);
    }
    directory.extend(payload);
    directory
}

pub fn build(icon: &str, title: &str) {
    let source = format!("../DesktopKit/assets/{icon}.svg");
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rerun-if-changed=../DesktopKit/resource.rs");
    println!("cargo:rerun-if-changed=../Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("tool.ico"), ico(&fs::read(source).unwrap())).unwrap();
    let binary = env!("CARGO_PKG_NAME");
    let version = env!("CARGO_PKG_VERSION");
    let pre = env!("CARGO_PKG_VERSION_PRE")
        .rsplit('.')
        .next()
        .and_then(|n| n.parse::<u16>().ok())
        .unwrap_or_default();
    let numeric = format!(
        "{},{},{},{pre}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    let rc = out.join("tool.rc");
    fs::write(
        &rc,
        format!(
            r#"
1 ICON "tool.ico"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004L
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404B0"
    BEGIN
      VALUE "CompanyName", "JONA"
      VALUE "FileDescription", "{title}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "MAC Desktop"
      VALUE "ProductVersion", "{version}"
      VALUE "InternalName", "{binary}"
      VALUE "OriginalFilename", "{binary}.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0804, 1200
  END
END
"#
        ),
    )
    .unwrap();
    embed_resource::compile(rc, embed_resource::ParamsIncludeDirs(&[out.as_path()]))
        .manifest_required()
        .unwrap();
}
