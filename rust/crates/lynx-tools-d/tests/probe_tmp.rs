#[test]
fn write_state() {
    std::fs::write("/tmp/opencode/poizone_state.bin", lynx_dsp_b::poi_zone::default_state()).unwrap();
}
