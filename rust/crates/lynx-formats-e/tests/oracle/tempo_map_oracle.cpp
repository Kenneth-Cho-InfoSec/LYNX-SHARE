// C++ oracle for TempoMap (src/core/DawProject.cpp).
//
// The TempoMap struct itself is NOT in this file: generate.sh slices it verbatim from
// DawProject.cpp into oracle_slices.h (see README.md in this directory), so this harness can
// never drift from the source it checks. Only the TempoAutomation import loop (DawProject.cpp
// lines 2215-2229) is replicated below as fromPoints(), because it reads XML elements; its body
// is copied step for step.
//
// Output: tests/data/tempo_map_oracle_vectors.txt, one case per line, f64 values as their exact
// bit patterns (16 hex digits). Kinds: sec / beat / seg / from — see tests/tempo_map_oracle.rs
// for the reader. The PRNG is a fixed-seed splitmix64, so the output is byte-for-byte
// reproducible on any IEEE-754 platform with a correctly rounded libm (pow/log/exp-free here:
// only log/exp, both from libm).
#include "oracle_slices.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <utility>
#include <vector>

namespace
{
// splitmix64: deterministic across platforms (no <random> distribution differences).
struct Rng
{
    std::uint64_t s;
    explicit Rng (std::uint64_t seed) : s (seed) {}
    std::uint64_t next()
    {
        std::uint64_t z = (s += 0x9e3779b97f4a7c15ULL);
        z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
        z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
        return z ^ (z >> 31);
    }
    double uniform (double lo, double hi) // [lo, hi)
    {
        return lo + (hi - lo) * (double) (next() >> 11) * (1.0 / 9007199254740992.0);
    }
    int integer (int lo, int hi) // inclusive
    {
        return lo + (int) (next() % (std::uint64_t) (hi - lo + 1));
    }
    bool chance (double p)
    {
        return uniform (0.0, 1.0) < p;
    }
};

void bits (double v)
{
    std::uint64_t u;
    std::memcpy (&u, &v, 8);
    std::printf (" %016llx", (unsigned long long) u);
}

// The TempoAutomation import loop (DawProject.cpp lines 2215-2229), raw points instead of XML:
// stable-sort by time, seconds follow the map-so-far, a linear previous point solves the ramp.
TempoMap fromPoints (double base, const std::vector<std::pair<double, std::pair<double, bool>>>& in, bool seconds)
{
    (void) base;
    TempoMap tempo;
    tempo.base = base;
    auto raw = in;
    std::stable_sort (raw.begin(), raw.end(), [] (auto& a, auto& b) { return a.first < b.first; });
    for (const auto& [t, v] : raw)
    {
        double beat = t;
        if (seconds)
            beat = tempo.beatAt (t); // (the map so far: the points before this one)
        if (seconds && ! tempo.pts.empty() && tempo.pts.back().linear)
        {
            const auto& a = tempo.pts.back();
            const auto s0 = tempo.secondsAt (a.beat);
            beat = std::abs (v.first - a.bpm) < 1e-9 ? a.beat + (t - s0) * a.bpm / 60.0
                                                      : a.beat + (t - s0) * (v.first - a.bpm) / (60.0 * std::log (v.first / a.bpm));
        }
        tempo.pts.push_back ({ beat, std::max (1.0, v.first), v.second });
    }
    return tempo;
}

double anyBpm (Rng& r)
{
    if (r.chance (0.10))
    {
        static const double edges[] = { 1.0, 10.0, 60.0, 120.0, 522.0, 2000.0 };
        return edges[r.integer (0, 5)];
    }
    return r.chance (0.7) ? r.uniform (10.0, 522.0) : r.uniform (1.0, 2000.0);
}

TempoMap anyMap (Rng& r, double& baseOut)
{
    TempoMap m;
    m.base = r.uniform (0.25, 300.0);
    baseOut = m.base;
    const int n = r.integer (0, 6);
    double beat = r.uniform (-8.0, 4.0);
    for (int i = 0; i < n; ++i)
    {
        if (i > 0)
            beat += r.uniform (0.25, 12.0); // strictly increasing: no degenerate segments
        m.pts.push_back ({ beat, anyBpm (r), r.chance (0.5) });
    }
    return m;
}

void printMap (const TempoMap& m)
{
    bits (m.base);
    std::printf (" %zu", m.pts.size());
    for (const auto& p : m.pts)
    {
        bits (p.beat);
        bits (p.bpm);
        std::printf (" %d", p.linear ? 1 : 0);
    }
}
} // namespace

int main()
{
    Rng r (0x4c594e58ULL); // "LYNX" fixed seed: see README.md
    constexpr int cases = 1500;

    for (int i = 0; i < cases; ++i)
    {
        double base;
        const auto m = anyMap (r, base);
        double probe = r.uniform (-50.0, 55.0);
        if (r.chance (0.10) && ! m.pts.empty())
            probe = m.pts[r.integer (0, (int) m.pts.size() - 1)].beat;
        std::printf ("sec");
        printMap (m);
        bits (probe);
        bits (m.secondsAt (probe));
        std::printf ("\n");
    }
    for (int i = 0; i < cases; ++i)
    {
        double base;
        const auto m = anyMap (r, base);
        const double probe = r.uniform (-800.0, 1300.0);
        std::printf ("beat");
        printMap (m);
        bits (probe);
        bits (m.beatAt (probe));
        std::printf ("\n");
    }
    for (int i = 0; i < cases; ++i)
    {
        const double bpm = r.chance (0.10) ? (r.chance (0.5) ? 1.0 : 120.0) : r.uniform (1.0, 300.0);
        const bool linear = r.chance (0.5);
        const double bpmEnd = r.uniform (1.0, 400.0);
        const double beats = r.uniform (-5.0, 50.0);
        const TempoMap::P a { 0.0, bpm, linear };
        const TempoMap m;
        std::printf ("seg");
        bits (bpm);
        std::printf (" %d", linear ? 1 : 0);
        bits (bpmEnd);
        bits (beats);
        bits (m.secondsOfSegment (a, bpmEnd, beats));
        std::printf ("\n");
    }
    for (int i = 0; i < cases; ++i)
    {
        const bool seconds = r.chance (0.5);
        const double base = r.uniform (0.25, 300.0);
        const int n = r.integer (0, 6);
        std::vector<std::pair<double, std::pair<double, bool>>> raw;
        double t = r.uniform (-10.0, 0.0);
        for (int k = 0; k < n; ++k)
        {
            if (k > 0)
                t += seconds ? r.uniform (0.25, 8.0) : r.uniform (-4.0, 8.0); // unsorted input, sorted inside
            double bpm;
            if (r.chance (0.15))
            {
                static const double edges[] = { 0.0, 0.5, 1.0, 120.0, 522.0 };
                bpm = edges[r.integer (0, 4)]; // includes the max(1.0, bpm) clamp
            }
            else
                bpm = r.uniform (0.0, 300.0);
            if (seconds && bpm == 0.0)
                bpm = 0.5; // log(0) would enter the ramp solve; the clamp edge is covered above
            raw.push_back ({ t, { bpm, r.chance (0.5) } });
        }
        const auto m = fromPoints (base, raw, seconds);
        std::printf ("from %d", seconds ? 1 : 0);
        bits (base);
        std::printf (" %zu", raw.size());
        for (const auto& [time, v] : raw)
        {
            bits (time);
            bits (v.first);
            std::printf (" %d", v.second ? 1 : 0);
        }
        std::printf (" %zu", m.pts.size());
        for (const auto& p : m.pts)
        {
            bits (p.beat);
            bits (p.bpm);
        }
        std::printf ("\n");
    }
    return 0;
}
