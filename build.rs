fn main() {
    println!("cargo:rerun-if-changed=assets/flexypad.rc");
    println!("cargo:rerun-if-changed=assets/flexypad.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/flexypad.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed the application icon");
    }
}
