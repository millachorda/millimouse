#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("icon.ico");
    let data = icon::ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256]);
    if std::fs::read(&path).ok().as_deref() != Some(&data[..]) {
        std::fs::write(&path, &data).unwrap();
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id(path.to_str().unwrap(), "1");
        res.set("ProductName", "MilliMouse");
        res.set("FileDescription", "MilliMouse");
        res.compile().unwrap();
    }
}
