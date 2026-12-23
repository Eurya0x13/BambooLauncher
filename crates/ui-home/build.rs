fn main() {
    let root = "src/terrain/generator";
    println!("cargo:rerun-if-changed={root}");

    cc::Build::new()
        .cpp(true)
        .cpp_link_stdlib(None)
        .std("c++20")
        .flag_if_supported("-ffp-contract=off")
        .flag_if_supported("-fno-exceptions")
        .flag_if_supported("-fno-rtti")
        .file(format!("{root}/archipelago.cc"))
        .compile("bamboo_island");
}
