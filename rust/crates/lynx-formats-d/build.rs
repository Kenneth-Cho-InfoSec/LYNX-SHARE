// The vendored xxHash (third_party/xxhash, BSD-2-Clause) compiled in, as the C++ includes it inline in
// CacheCheck.cpp: the disk cache's XXH3-64 hashes must stay bit-exact with files other LYNX versions wrote.
fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let xxhash = root.join("../../../third_party/xxhash");
    cc::Build::new()
        .file(root.join("src/xxhash_shim.c"))
        .include(&xxhash)
        .warnings(false)
        .compile("lynx_xxhash");
    println!("cargo:rerun-if-changed={}", xxhash.join("xxhash.h").display());
    println!("cargo:rerun-if-changed=src/xxhash_shim.c");
}
