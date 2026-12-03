fn main() {
    println!("cargo:rerun-if-changed=assets/winbelt.ico");
    embed_resource::compile("winbelt.rc", embed_resource::NONE).manifest_optional().unwrap();
}
