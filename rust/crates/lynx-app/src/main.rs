// The `lynx` binary: all of the entry point lives in the library so the tests can drive it.
fn main() {
    std::process::exit(lynx_app::run(std::env::args().skip(1)));
}
