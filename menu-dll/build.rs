fn main() {
    println!("cargo:rerun-if-changed=../assets/crop.ico");
    embed_resource::compile("menu.rc", embed_resource::NONE).manifest_optional().unwrap();
}
