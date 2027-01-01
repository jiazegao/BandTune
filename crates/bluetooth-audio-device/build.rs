fn main() {
    println!("cargo:rerun-if-changed=../../third_party/sbc");
    // The player's version has one home, its manifest.
    println!("cargo:rerun-if-changed=../../Canopus.toml");
    let manifest = std::fs::read_to_string("../../Canopus.toml").expect("its manifest");
    let version = manifest
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("a version in it");
    println!("cargo:rustc-env=PLAYER_VERSION={version}");

    cc::Build::new()
        .file("../../third_party/sbc/sbc.c")
        .file("../../third_party/sbc/sbc_primitives.c")
        .file("../../third_party/sbc/canopus_sbc_wrapper.c")
        .include("../../third_party/sbc")
        .define("CANOPUS_FREESTANDING", "1")
        .flag("-ffreestanding")
        .flag("-fno-common")
        .flag("-fno-builtin")
        .flag("-Wno-unused-parameter")
        .flag("-Wno-ignored-attributes")
        .opt_level(3)
        .compile("canopus_sbc");
}
