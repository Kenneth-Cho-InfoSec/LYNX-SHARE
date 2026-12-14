// C++ oracle for the Crest / Sentry / Facet / EQ8 parameter laws (the golden table).
//
// The law functions are NOT in this file: generate.sh slices them verbatim from
// src/core/DynamicsSuite.cpp, src/core/FacetEq.cpp, src/core/AlsDevices.cpp and
// src/core/AlsDevicesLot2.cpp (plus the enums/constants from the matching headers) into
// golden_slices.h — see README.md in this directory. This driver only fixes the sweep
// (v = k/256 for k = 0..256, the same grid tests/golden_laws.rs reads) and the input
// transform of each row, mirroring law_bits() there.
//
// Output: tests/golden_laws.txt — one row per law in the order below, 257 values each as
// %016llx (f32 bits zero-extended, f64 bits, or the plain int for facet.slope_db).
// The grid is fixed (no PRNG): regeneration is byte-for-byte deterministic.
#include "golden_slices.h"

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <functional>

namespace
{
std::uint64_t dbits (double v)
{
    std::uint64_t u;
    std::memcpy (&u, &v, 8);
    return u;
}
std::uint64_t fbits (float v)
{
    std::uint32_t u;
    std::memcpy (&u, &v, 4);
    return u;
}
using LawFn = std::function<std::uint64_t (int, double, float)>;

void row (const char* name, const LawFn& fn)
{
    std::printf ("%s", name);
    for (int k = 0; k <= 256; ++k)
    {
        const double x = (double) k / 256.0;
        const float f = (float) x;
        std::printf (" %016llx", (unsigned long long) fn (k, x, f));
    }
    std::printf ("\n");
}
} // namespace

int main()
{
    namespace C = lynx::dyn::crest;
    namespace S = lynx::dyn::sentry;
    namespace F = lynx::facet;
    namespace A = lynx::alsdev;

    row ("crest.threshold_db", [] (int, double, float f) { return dbits (C::thresholdDb (f)); });
    row ("crest.knee_db", [] (int, double, float f) { return dbits (C::kneeDb (f)); });
    row ("crest.range_db", [] (int, double, float f) { return dbits (C::rangeDb (f)); });
    row ("crest.hold_ms", [] (int, double, float f) { return dbits (C::holdMs (f)); });
    row ("crest.hold_value", [] (int, double x, float) { return fbits (C::holdValue (x * 500.0)); });
    row ("crest.lookahead_ms", [] (int, double, float f) { return dbits (C::lookaheadMs (f)); });
    row ("crest.max_lookahead_ms", [] (int, double, float f) { return dbits (C::maxLookaheadMs (f)); });
    row ("crest.trim_db", [] (int, double, float f) { return dbits (C::trimDb (f)); });
    row ("crest.ratio_of", [] (int, double, float f) { return dbits (C::ratioOf (f)); });
    row ("crest.ratio_value", [] (int, double x, float) { return fbits (C::ratioValue (1.0 + x * 99.0)); });
    row ("crest.attack_ms", [] (int, double, float f) { return dbits (C::attackMs (f)); });
    row ("crest.attack_value", [] (int, double x, float) { return fbits (C::attackValue (0.005 + x * (250.0 - 0.005))); });
    row ("crest.release_ms", [] (int, double, float f) { return dbits (C::releaseMs (f)); });
    row ("crest.release_value", [] (int, double x, float) { return fbits (C::releaseValue (10.0 + x * (2500.0 - 10.0))); });
    row ("crest.style_value", [] (int k, double, float) { return fbits (C::styleValue ((C::Style) (k % 11))); });
    row ("crest.voicing_value", [] (int k, double, float) { return fbits (C::voicingValue ((C::Style) (k % 14))); });

    row ("sentry.threshold_db", [] (int, double, float f) { return dbits (S::thresholdDb (f)); });
    row ("sentry.ratio_of", [] (int, double, float f) { return dbits (S::ratioOf (f)); });
    row ("sentry.range_db", [] (int, double, float f) { return dbits (S::rangeDb (f)); });
    row ("sentry.attack_ms", [] (int, double, float f) { return dbits (S::attackMs (f)); });
    row ("sentry.release_ms", [] (int, double, float f) { return dbits (S::releaseMs (f)); });
    row ("sentry.hold_ms", [] (int, double, float f) { return dbits (S::holdMs (f)); });
    row ("sentry.knee_db", [] (int, double, float f) { return dbits (S::kneeDb (f)); });
    row ("sentry.lookahead_ms", [] (int, double, float f) { return dbits (S::lookaheadMs (f)); });
    row ("sentry.filter_hz", [] (int, double, float f) { return dbits (S::filterHz (f)); });
    row ("sentry.filter_value", [] (int, double x, float) { return fbits (S::filterValue (5.0 + x * (30000.0 - 5.0))); });
    row ("sentry.up_threshold_db", [] (int, double, float f) { return dbits (S::upThresholdDb (f)); });
    row ("sentry.up_ratio_of", [] (int, double, float f) { return dbits (S::upRatioOf (f)); });
    row ("sentry.style_value", [] (int k, double, float) { return fbits (S::styleValue ((S::Style) (k % 5))); });
    row ("sentry.hysteresis_db", [] (int k, double, float) { return dbits (S::hysteresisDb ((S::Style) (k % 5))); });
    row ("alsdev.sentry_attack_value", [] (int, double x, float) { return fbits (A::sentryAttackValue (x * 1000.0)); });
    row ("alsdev.sentry_hold_value", [] (int, double x, float) { return fbits (A::sentryHoldValue (x * 250.0)); });
    row ("alsdev.sentry_release_value", [] (int, double x, float) { return fbits (A::sentryReleaseValue (x * 5000.0)); });

    row ("facet.hz_value", [] (int, double x, float) { return fbits (F::hzValue (10.0 + x * (30000.0 - 10.0))); });
    row ("facet.hz", [] (int, double, float f) { return dbits (F::hz (f)); });
    row ("facet.gain_value", [] (int, double x, float) { return fbits (F::gainValue (-30.0 + x * 60.0)); });
    row ("facet.gain_db", [] (int, double, float f) { return dbits (F::gainDb (f)); });
    row ("facet.q_value", [] (int, double x, float) { return fbits (F::qValue (0.025 + x * (40.0 - 0.025))); });
    row ("facet.q", [] (int, double, float f) { return dbits (F::q (f)); });
    row ("facet.range_value", [] (int, double x, float) { return fbits (F::rangeValue (-30.0 + x * 60.0)); });
    row ("facet.range_db", [] (int, double, float f) { return dbits (F::rangeDb (f)); });
    row ("facet.threshold_value", [] (int, double x, float) { return fbits (F::thresholdValue (-80.0 + x * 80.0)); });
    row ("facet.threshold_db", [] (int, double, float f) { return dbits (F::thresholdDb (f)); });
    row ("facet.attack_ms", [] (int, double, float f) { return dbits (F::attackMs (f)); });
    row ("facet.release_ms", [] (int, double, float f) { return dbits (F::releaseMs (f)); });
    row ("facet.output_db", [] (int, double, float f) { return dbits (F::outputDb (f)); });
    row ("facet.slope_value", [] (int k, double, float) { return fbits (F::slopeValue (F::slopes[(std::size_t) (k % 9)])); });
    row ("facet.slope_db", [] (int, double, float f) { return (std::uint64_t) (std::uint64_t) F::slopeDb (f); });
    row ("facet.shape_value", [] (int k, double, float) {
        static const F::Shape shapes[] = { F::Shape::off, F::Shape::bell, F::Shape::lowShelf, F::Shape::highShelf, F::Shape::lowCut,
                                            F::Shape::highCut, F::Shape::notch, F::Shape::bandPass, F::Shape::tiltShelf, F::Shape::flatTilt,
                                            F::Shape::allPass };
        return fbits (F::shapeValue (shapes[k % 11]));
    });
    row ("facet.placement_value", [] (int k, double, float) { return fbits (F::placementValue ((F::Placement) (k % 5))); });

    row ("alsdev.eq8_adaptive_q", [] (int, double x, float) { return dbits (A::eq8AdaptiveQ (0.5 + x, -60.0 + x * 120.0, 1.0 + x * 3.0)); });
    row ("alsdev.eq8_cut_section_scale", [] (int, double x, float) { return dbits (A::eq8CutSectionScale (0.025 + x * (40.0 - 0.025))); });
    row ("alsdev.eq8_shelf_cookbook_q", [] (int, double x, float) { return dbits (A::eq8ShelfCookbookQ (0.025 + x * (40.0 - 0.025))); });
    row ("alsdev.facet_q.lowcut48", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::lowCut48, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.lowcut12", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::lowCut12, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.lowshelf", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::lowShelf, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.bell", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::bell, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.notch", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::notch, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.highshelf", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::highShelf, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.highcut12", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::highCut12, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q.highcut48", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::highCut48, 0.025 + x * (40.0 - 0.025), 1.0)); });
    row ("alsdev.facet_q_bell_adaptive", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::bell, 0.025 + x * (40.0 - 0.025), 0.5 + x * 2.0)); });
    row ("alsdev.facet_q_lowshelf_adaptive", [] (int, double x, float) { return dbits (A::facetQ (A::Eq8Mode::lowShelf, 0.025 + x * (40.0 - 0.025), 0.5 + x * 2.0)); });
    return 0;
}
