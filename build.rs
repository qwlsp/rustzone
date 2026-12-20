fn main() {
    println!("cargo:rerun-if-changed=packaging/rustzone.ico");
    println!("cargo:rerun-if-changed=packaging/rustzone.manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/rustzone.ico");
        res.set_manifest_file("packaging/rustzone.manifest");
        res.set("ProductName", "RustZone");
        res.set(
            "FileDescription",
            "Native student client for DMU LearningZone",
        );
        res.set("LegalCopyright", "MIT License");
        res.compile().expect("Failed to compile Windows resources");
    }
}
