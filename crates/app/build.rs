fn main() {
    println!("cargo::rerun-if-changed=glass.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/glass.manifest");
        println!("cargo::rustc-link-arg-bin=glass=/MANIFEST:EMBED");
        println!("cargo::rustc-link-arg-bin=glass=/MANIFESTINPUT:{manifest}");
    }
}
