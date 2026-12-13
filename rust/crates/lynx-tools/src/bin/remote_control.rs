// remote_control: independent client for the opt-in LYNX Remote Control API.
// Port of examples/remote_control.py. Defaults to read-only status.

fn main() {
    let code = lynx_tools::remote_control::run(std::env::args().skip(1));
    std::process::exit(code);
}
