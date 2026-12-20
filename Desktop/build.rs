fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=desktop.rc");
    println!("cargo:rerun-if-changed=../MAC-UI/src/static/icons/mac-ui/icon.ico");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let revision = env!("CARGO_PKG_VERSION_PRE")
        .rsplit('.')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let version = format!(
        "#define APP_VERSION \"{}\"\n#define FILE_VERSION {},{},{},{}\n",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        revision,
    );
    std::fs::write(out.join("mac_desktop_version.h"), version).unwrap();
    embed_resource::compile(
        "desktop.rc",
        embed_resource::ParamsIncludeDirs(&[out.as_path()]),
    )
    .manifest_required()
    .unwrap();
}
