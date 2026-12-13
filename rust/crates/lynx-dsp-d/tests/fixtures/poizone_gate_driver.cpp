// C++ oracle for the PoiZone Gate (`dspb.poi_gate`).
//
// The Gate only runs inside the PoiZone `Engine`, and that engine (like `Gate`
// itself) is internal to the anonymous namespace in `src/core/PoiZone.cpp`:
// there is no public render entry for it, and the public reference renderer
// only reaches it through `Plugin` with its default gate settings. So this
// driver includes the internal engine source directly and drives `Engine`
// exactly as the Rust case in `tests/parity.rs` does. It must therefore NOT
// be linked against `build-cpp/liblynx_core.a` (that archive's `PoiZone.o`
// would duplicate every symbol defined here); the header-only dependencies
// of `PoiZone.cpp` are enough:
//
//   c++ -O2 -std=gnu++20 -ffp-contract=off -I src -I third_party/sse2neon \
//       rust/crates/lynx-dsp-d/tests/fixtures/poizone_gate_driver.cpp \
//       -o /tmp/poizone_gate_driver
//
// Prints one fixture line: name|tolerance|basis|stride|f32 bits (hex).
// Stride 16 over the interleaved render stores every 8th frame, so the
// stored vector spans 4096 frames and the gate's first step change (gate
// divisor 0.5 at 120 BPM and 48 kHz: one step per 3000 frames).
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <vector>

#include "core/PoiZone.cpp"

int main()
{
    const auto state = lynx::poizoneDefaultState();
    lynx::Engine e;
    e.construct();
    e.loadState(state);
    e.setRate(48000.0);
    e.setParam(47, 0.8f); // gate mix
    e.setParam(48, 0.5f); // gate smooth
    for (int i = 0; i < 16; ++i) // gate steps 48+i: 1, 0, 1, 0, … (setParam stores 1 − trunc(v))
        e.setParam(49 + i, (float) (i % 2));
    e.setParam(79, 0.5f); // gate speed: divisor 0.5
    e.noteOn(60, 100);
    e.noteOn(67, 90);
    // Host level tables as `Plugin::tables()` computes them for Final.Vol = 1,
    // Final.Pan = 0 (law A); without them the voices render silence. The pitch
    // table is 0 for both keys at zero pitch offset, as in the Rust case.
    const double t = 0.78539816339744831;
    for (int key : {60, 67})
    {
        e.hostTL[key] = (float) std::cos(t);
        e.hostTR[key] = (float) std::sin(t);
    }

    constexpr int frames = 4096;
    std::vector<float> outL(frames, 0.0f), outR(frames, 0.0f);
    for (int c0 = 0; c0 < frames; c0 += 64)
        e.process(outL.data() + c0, outR.data() + c0, 64);

    std::printf("dspb.poi_gate|1e-06|cpp|16|");
    bool first = true;
    for (int i = 0; i < 2 * frames; i += 16)
    {
        const float v = (i % 2 == 0) ? outL[(std::size_t) (i / 2)] : outR[(std::size_t) (i / 2)];
        std::uint32_t u;
        std::memcpy(&u, &v, 4);
        std::printf("%s%08x", first ? "" : ",", u);
        first = false;
    }
    std::printf("\n");
    return 0;
}
