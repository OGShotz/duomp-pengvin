fn main() {
    println!("cargo:rerun-if-changed=src/wardrobe.c");
    println!("cargo:rerun-if-changed=src/paint.c");
    println!("cargo:rerun-if-changed=src/exact.c");
    println!("cargo:rerun-if-changed=src/starts.c");
    println!("cargo:rerun-if-changed=src/safely.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        cc::Build::new().file("src/wardrobe.c").file("src/exact.c").file("src/paint.c").file("src/starts.c").file("src/safely.c").compile("wardrobe");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rerun-if-changed=pengvin/c/windows.h");
        cc::Build::new().include("pengvin/c").file("src/wardrobe.c").file("src/exact.c").file("src/paint.c").file("src/starts.c")
            .flag("-Wno-return-type").flag("-fno-strict-aliasing").compile("wardrobe");
    }
}
