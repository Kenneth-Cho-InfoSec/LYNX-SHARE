// C++ oracle for the dawproject_windows laws (src/core/DawProject.cpp Imp).
//
// The structs and one-line laws are NOT in this file: generate.sh slices them verbatim from
// DawProject.cpp / Song.h / Song.cpp into oracle_slices.h (TempoMap, Pass + passesOf, Win,
// Scope, Law, gainOfVolume, panOfValue, meterUnit, maxFaderGain, minTempo/maxTempo +
// valueFromTempo, faderPosition, ppq + ticksOf) — see README.md in this directory.
//
// The Imp method bodies that operate on Song/Clip objects (readClip's window loop, readPoints'
// window match, readNotes' bounds and clip geometry, readAudio's warp cleaning and clip
// geometry, mapValue, finishSignatures' first-point rule, toBeats/spanBeats) are transcribed
// below with the Song-side types replaced by the plain output structs they fill. Each body is
// copied step for step from the C++ cited in its comment.
//
// Output: tests/data/dawproject_windows_oracle_vectors.txt, one case per line, f64 as exact bit
// patterns (16 hex), f32 as 8 hex, integers decimal. Fixed-seed splitmix64: reproducible.
#include "oracle_slices.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <utility>
#include <vector>

namespace
{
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
    double uniform (double lo, double hi)
    {
        return lo + (hi - lo) * (double) (next() >> 11) * (1.0 / 9007199254740992.0);
    }
    int integer (int lo, int hi)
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
void bitsF (float v)
{
    std::uint32_t u;
    std::memcpy (&u, &v, 4);
    std::printf (" %08x", u);
}
const char* nameTok (const std::string& n)
{
    return n.empty() ? "-" : n.c_str();
}
void printWin (const Win& w)
{
    bits (w.off);
    bits (w.from);
    bits (w.to);
    bits (w.fadeIn);
    bits (w.fadeOut);
    std::printf (" %d %s %u", w.muted ? 1 : 0, nameTok (w.name), w.colour);
}
Win readWin (Rng& r)
{
    static const char* names[] = { "", "w0", "Clip", "Lead" };
    Win w;
    w.off = r.uniform (-20.0, 20.0);
    if (r.chance (0.30))
    {
        w.from = -1.0e18;
        w.to = 1.0e18;
    }
    else
    {
        w.from = r.uniform (-10.0, 20.0);
        w.to = w.from + r.uniform (-2.0, 25.0);
    }
    w.fadeIn = r.chance (0.15) ? 0.0 : r.uniform (-1.0, 5.0);
    w.fadeOut = r.chance (0.15) ? 0.0 : r.uniform (-1.0, 5.0);
    w.muted = r.chance (0.3);
    w.name = names[r.integer (0, 3)];
    w.colour = (std::uint32_t) r.integer (0, 8);
    return w;
}
std::vector<Win> anyWins (Rng& r, int lo, int hi)
{
    std::vector<Win> out;
    const int n = r.integer (lo, hi);
    for (int i = 0; i < n; ++i)
        out.push_back (readWin (r));
    return out;
}
void printWins (const std::vector<Win>& ws)
{
    std::printf (" %zu", ws.size());
    for (const auto& w : ws)
        printWin (w);
}
TempoMap anyTempo (Rng& r)
{
    TempoMap m;
    m.base = r.uniform (0.25, 300.0);
    const int n = r.integer (0, 4);
    double beat = r.uniform (-8.0, 4.0);
    for (int i = 0; i < n; ++i)
    {
        if (i > 0)
            beat += r.uniform (0.25, 12.0);
        m.pts.push_back ({ beat, r.uniform (10.0, 522.0), r.chance (0.5) });
    }
    return m;
}

// --- transcribed Imp bodies ---------------------------------------------------------------------------------------

// toBeats / spanBeats (DawProject.cpp lines 714-718)
double toBeats (double v, const Scope& s, const TempoMap& tempo, double bpm)
{
    return ! s.seconds ? v : s.top ? tempo.beatAt (v) : v * bpm / 60.0;
}
double spanBeats (double t, double d, const Scope& s, const TempoMap& tempo, double bpm)
{
    return ! s.seconds ? d : s.top ? tempo.beatAt (t + d) - tempo.beatAt (t) : d * bpm / 60.0;
}

// readClip's inner-window loop (DawProject.cpp lines 1412-1428); clip colour passed as has+value.
std::vector<Win> expandClipWins (const std::vector<Win>& parentWins, double tb, const std::vector<Pass>& passes,
                                 double fadeIn, double fadeOut, bool enabled, const std::string& name,
                                 bool hasColour, std::uint32_t colour)
{
    std::vector<Win> inner;
    for (const auto& w : parentWins)
        for (std::size_t k = 0; k < passes.size(); ++k)
        {
            const auto& p = passes[k];
            const auto dshift = tb + p.at - p.from;
            Win x;
            x.from = std::max (p.from, w.from - dshift);
            x.to = std::min (p.to, w.to - dshift);
            if (x.to <= x.from + 1e-12)
                continue;
            x.off = dshift + w.off;
            x.fadeIn = k == 0 && std::abs (x.from - p.from) < 1e-9 ? fadeIn : std::abs (x.from - (w.from - dshift)) < 1e-9 ? w.fadeIn : 0.0;
            x.fadeOut = k + 1 == passes.size() && std::abs (x.to - p.to) < 1e-9 ? fadeOut : std::abs (x.to - (w.to - dshift)) < 1e-9 ? w.fadeOut : 0.0;
            x.muted = w.muted || ! enabled;
            x.name = name.empty() ? w.name : name;
            x.colour = hasColour ? colour : w.colour;
            inner.push_back (std::move (x));
        }
    return inner;
}

struct RawPoint
{
    double beat, value;
    bool linear;
    int num, den;
};

// readPoints' window match (DawProject.cpp lines 1793-1798)
bool pointThroughWins (const std::vector<Win>& wins, double t, double value, bool linear, int num, int den, RawPoint& out)
{
    for (const auto& w : wins)
        if (! w.bounded() || (t >= w.from - 1e-9 && t <= w.to + 1e-9))
        {
            out = { t + w.off, value, linear, num, den };
            return true;
        }
    return false;
}

// readNotes' bounds (lines 1459-1472)
void notesBounds (const std::vector<std::pair<double, double>>& notes, const std::vector<Win>& wins,
                  double& lo, double& hi, double& shift)
{
    lo = 1.0e18;
    hi = -1.0e18;
    for (const auto& [t, span] : notes)
    {
        lo = std::min (lo, t);
        hi = std::max (hi, t + span);
    }
    if (notes.empty())
        lo = hi = 0.0;
    for (const auto& w : wins)
        if (w.bounded())
            lo = std::min (lo, w.from);
    shift = lo < 0.0 ? -lo : 0.0;
}

struct PatGeom
{
    std::int64_t start, length, offset;
    bool muted;
};

// readNotes' per-window clip geometry (lines 1507-1527)
std::vector<PatGeom> patternGeoms (const std::vector<Win>& wins, double lo, double hi, double shift)
{
    std::vector<PatGeom> out;
    for (const auto& w : wins)
    {
        const auto from = w.bounded() ? w.from : std::max (w.from, lo);
        const auto to = w.bounded() ? w.to : std::min (w.to, std::max (hi, lo + 1.0 / ppq));
        PatGeom c;
        c.start = ticksOf (from + w.off);
        c.length = ticksOf (to - from);
        c.offset = std::max<std::int64_t> (0, ticksOf (from + shift));
        c.muted = w.muted;
        if (c.start < 0)
        {
            c.offset -= c.start;
            c.length += c.start;
            c.start = 0;
        }
        if (c.length > 0)
            out.push_back (c);
    }
    return out;
}

struct WarpClean
{
    std::vector<std::pair<double, double>> warp; // (seconds, beats)
    double b0 = 0.0;
    bool single = false;
};

// readAudio's mark cleaning (lines 1651-1677)
WarpClean cleanWarps (std::vector<std::pair<double, double>> marks, double seconds, double bpm)
{
    WarpClean out;
    std::sort (marks.begin(), marks.end());
    std::vector<std::pair<double, double>> clean;
    for (const auto& m : marks)
        if (clean.empty() || (m.first > clean.back().first + 1e-9 && m.second > clean.back().second + 1e-9))
            clean.push_back (m);
    if (clean.size() >= 2)
    {
        const auto slope0 = (clean[1].second - clean[0].second) / (clean[1].first - clean[0].first);
        out.b0 = clean[0].second - clean[0].first * slope0;
        if (clean[0].first > 1e-9)
            out.warp.push_back ({ 0.0, 0.0 });
        for (const auto& [sec, beat] : clean)
            out.warp.push_back ({ sec, beat - out.b0 });
        if (out.warp.front().first <= 1e-9)
            out.warp.front() = { 0.0, 0.0 };
        const auto n = clean.size();
        const auto slopeN = (clean[n - 1].second - clean[n - 2].second) / (clean[n - 1].first - clean[n - 2].first);
        if (seconds > out.warp.back().first + 1e-6)
            out.warp.push_back ({ seconds, out.warp.back().second + (seconds - out.warp.back().first) * slopeN });
    }
    else if (clean.size() == 1)
    {
        out.b0 = clean[0].second - clean[0].first * bpm / 60.0;
        out.single = true; // (the C++ also notes it as approximated)
    }
    return out;
}

// readAudio line 1710
double warpContentEnd (const WarpClean& c, double seconds, double bpm)
{
    return c.warp.size() >= 2 ? c.b0 + c.warp.back().second : c.b0 + seconds * bpm / 60.0;
}

struct AudioGeom
{
    std::int64_t start, length, offset;
    float offsetFraction;
    std::int64_t fadeIn, fadeOut;
    bool muted;
};

// readAudio's per-window clip geometry (lines 1711-1744)
std::vector<AudioGeom> audioGeoms (const std::vector<Win>& wins, double b0, double contentEnd)
{
    std::vector<AudioGeom> out;
    for (const auto& w : wins)
    {
        auto from = w.bounded() ? w.from : std::max (w.from, b0);
        auto to = w.bounded() ? w.to : std::min (w.to, contentEnd);
        if (to <= from + 1e-9)
            continue;
        AudioGeom c;
        c.start = ticksOf (from + w.off);
        c.length = ticksOf (to - from);
        auto off = (from - b0) * ppq;
        if (off < 0.0)
        {
            const auto cut = (std::int64_t) std::llround (-off);
            c.start += cut;
            c.length -= cut;
            off = 0.0;
        }
        c.offset = (std::int64_t) std::llround (off);
        c.offsetFraction = (float) (off - (double) c.offset);
        c.fadeIn = std::clamp (ticksOf (w.fadeIn), (std::int64_t) 0, std::max<std::int64_t> (0, c.length));
        c.fadeOut = std::clamp (ticksOf (w.fadeOut), (std::int64_t) 0, std::max<std::int64_t> (0, c.length));
        c.muted = w.muted;
        if (c.start < 0)
        {
            c.offset -= c.start;
            c.length += c.start;
            c.start = 0;
        }
        if (c.length > 0)
            out.push_back (c);
    }
    return out;
}

struct LawTargetC
{
    Law law = Law::range;
    double min = 0.0, max = 1.0;
    std::string unit;
};

// mapValue (DawProject.cpp lines 1747-1759)
float mapValue (const LawTargetC& t, double v, const std::string& unit)
{
    const auto u = unit.empty() ? t.unit : unit;
    switch (t.law)
    {
        case Law::fader: return faderPosition ((float) std::clamp (gainOfVolume (v, u, t.max), 0.0, (double) maxFaderGain));
        case Law::pan: return (float) ((panOfValue (v, u, t.min, t.max) + 1.0) * 0.5);
        case Law::tempo: return std::clamp (valueFromTempo (v), 0.0f, 1.0f);
        case Law::range:
        case Law::signature: break;
    }
    return t.max > t.min ? (float) std::clamp ((v - t.min) / (t.max - t.min), 0.0, 1.0) : (float) std::clamp (v, 0.0, 1.0);
}

// finishSignatures' first-point rule (lines 2037-2041): beat ~0 with a valid meter unit and
// numerator 1..32 sets the song meter; anything else becomes a marker.
bool signatureInitial (double beat, int n, int d)
{
    return beat <= 1e-9 && meterUnit (d) == d && n >= 1 && n <= 32;
}

const char* units[] = { "", "linear", "decibel", "percent", "normalized", "hertz" };

void printTempo (const TempoMap& m)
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
    Rng r (0x4c594e58ULL ^ 0x190ULL); // fixed seed: see README.md
    constexpr int scopeCases = 800, expandCases = 1200, pointCases = 1000, notesCases = 800,
                  patCases = 1000, warpCases = 1200, audioCases = 1000, mapCases = 2000, sigCases = 800;

    for (int i = 0; i < scopeCases; ++i)
    {
        const auto tempo = anyTempo (r);
        const double bpm = r.uniform (10.0, 522.0);
        const bool seconds = r.chance (0.6), top = r.chance (0.5);
        const double t = r.uniform (-10.0, 60.0), d = r.uniform (-5.0, 60.0);
        Scope s;
        s.seconds = seconds;
        s.top = top;
        std::printf ("scope");
        printTempo (tempo);
        bits (bpm);
        std::printf (" %d %d", seconds ? 1 : 0, top ? 1 : 0);
        bits (t);
        bits (d);
        bits (toBeats (t, s, tempo, bpm));
        bits (spanBeats (t, d, s, tempo, bpm));
        std::printf ("\n");
    }
    for (int i = 0; i < expandCases; ++i)
    {
        const auto parents = anyWins (r, 1, 2);
        const double tb = r.uniform (-10.0, 30.0);
        const double duration = r.uniform (-1.0, 20.0), playStart = r.uniform (-5.0, 10.0);
        const bool loop = r.chance (0.7);
        const double loopStart = r.uniform (-5.0, 10.0);
        static const double loopLens[] = { -1.0, 0.0, 0.5 };
        const double loopEnd = loopStart + (r.chance (0.25) ? loopLens[r.integer (0, 2)] : r.uniform (0.0, 15.0));
        const double fadeIn = r.uniform (-1.0, 5.0), fadeOut = r.uniform (-1.0, 5.0);
        const bool enabled = r.chance (0.8);
        static const char* names[] = { "", "Clip", "Lead" };
        const std::string name = names[r.integer (0, 2)];
        const bool hasColour = r.chance (0.5);
        const std::uint32_t colour = (std::uint32_t) r.integer (0, 0xffffff);
        const auto passes = passesOf (duration, playStart, loop, loopStart, loopEnd);
        const auto out = expandClipWins (parents, tb, passes, fadeIn, fadeOut, enabled, name, hasColour, colour);
        std::printf ("expand");
        printWins (parents);
        bits (tb);
        bits (duration);
        bits (playStart);
        std::printf (" %d", loop ? 1 : 0);
        bits (loopStart);
        bits (loopEnd);
        bits (fadeIn);
        bits (fadeOut);
        std::printf (" %d %s %d %u", enabled ? 1 : 0, nameTok (name), hasColour ? 1 : 0, colour);
        printWins (out);
        std::printf ("\n");
    }
    for (int i = 0; i < pointCases; ++i)
    {
        const auto wins = anyWins (r, 1, 3);
        const double t = r.uniform (-15.0, 30.0), value = r.uniform (-2.0, 2.0);
        const bool linear = r.chance (0.5);
        const int num = r.integer (-2, 35), den = r.integer (-2, 35);
        RawPoint got {};
        const bool has = pointThroughWins (wins, t, value, linear, num, den, got);
        std::printf ("point");
        printWins (wins);
        bits (t);
        bits (value);
        std::printf (" %d %d %d %d", linear ? 1 : 0, num, den, has ? 1 : 0);
        bits (has ? got.beat : 0.0);
        bits (has ? got.value : 0.0);
        std::printf ("\n");
    }
    for (int i = 0; i < notesCases; ++i)
    {
        const int n = r.integer (0, 6);
        std::vector<std::pair<double, double>> notes;
        for (int k = 0; k < n; ++k)
            notes.push_back ({ r.uniform (-10.0, 20.0), r.uniform (-1.0, 10.0) });
        const auto wins = anyWins (r, 0, 3);
        double lo, hi, shift;
        notesBounds (notes, wins, lo, hi, shift);
        std::printf ("notesb %zu", notes.size());
        for (const auto& [t, span] : notes)
        {
            bits (t);
            bits (span);
        }
        printWins (wins);
        bits (lo);
        bits (hi);
        bits (shift);
        std::printf ("\n");
    }
    for (int i = 0; i < patCases; ++i)
    {
        const int n = r.integer (0, 6);
        std::vector<std::pair<double, double>> notes;
        for (int k = 0; k < n; ++k)
            notes.push_back ({ r.uniform (-10.0, 20.0), r.uniform (-1.0, 10.0) });
        const auto wins = anyWins (r, 1, 3);
        double lo, hi, shift;
        notesBounds (notes, wins, lo, hi, shift);
        const auto geoms = patternGeoms (wins, lo, hi, shift);
        std::printf ("patgeom %zu", notes.size());
        for (const auto& [t, span] : notes)
        {
            bits (t);
            bits (span);
        }
        printWins (wins);
        std::printf (" %zu", geoms.size());
        for (const auto& g : geoms)
            std::printf (" %lld %lld %lld %d", (long long) g.start, (long long) g.length, (long long) g.offset, g.muted ? 1 : 0);
        std::printf ("\n");
    }
    for (int i = 0; i < warpCases; ++i)
    {
        const int n = r.integer (0, 6);
        std::vector<std::pair<double, double>> marks;
        for (int k = 0; k < n; ++k)
            marks.push_back ({ r.uniform (-2.0, 30.0), r.uniform (-5.0, 60.0) });
        const double seconds = r.uniform (0.0, 40.0);
        const double bpm = r.chance (0.15) ? (r.chance (0.5) ? 1.0 : 120.0) : r.uniform (1.0, 300.0);
        const auto clean = cleanWarps (marks, seconds, bpm);
        std::printf ("warp %zu", marks.size());
        for (const auto& [sec, beat] : marks)
        {
            bits (sec);
            bits (beat);
        }
        bits (seconds);
        bits (bpm);
        std::printf (" %zu", clean.warp.size());
        for (const auto& [sec, beat] : clean.warp)
        {
            bits (sec);
            bits (beat);
        }
        bits (clean.b0);
        std::printf (" %d", clean.single ? 1 : 0);
        bits (warpContentEnd (clean, seconds, bpm));
        std::printf ("\n");
    }
    for (int i = 0; i < audioCases; ++i)
    {
        const auto wins = anyWins (r, 1, 3);
        const double b0 = r.uniform (-10.0, 20.0);
        const double contentEnd = b0 + r.uniform (-1.0, 30.0);
        const auto geoms = audioGeoms (wins, b0, contentEnd);
        std::printf ("audiogeom");
        printWins (wins);
        bits (b0);
        bits (contentEnd);
        std::printf (" %zu", geoms.size());
        for (const auto& g : geoms)
        {
            std::printf (" %lld %lld %lld", (long long) g.start, (long long) g.length, (long long) g.offset);
            bitsF (g.offsetFraction);
            std::printf (" %lld %lld %d", (long long) g.fadeIn, (long long) g.fadeOut, g.muted ? 1 : 0);
        }
        std::printf ("\n");
    }
    for (int i = 0; i < mapCases; ++i)
    {
        const int lawI = r.integer (0, 4);
        static const Law laws[] = { Law::fader, Law::pan, Law::range, Law::tempo, Law::signature };
        const double mn = r.uniform (-100.0, 100.0);
        const double mx = mn + (r.chance (0.15) ? 0.0 : r.chance (0.15) ? -10.0 : r.uniform (0.0, 200.0));
        const int targetUnit = r.integer (0, 5);
        const double v = r.uniform (-100.0, 500.0);
        const int unit = r.integer (0, 5);
        LawTargetC t;
        t.law = laws[lawI];
        t.min = mn;
        t.max = mx;
        t.unit = units[targetUnit];
        std::printf ("mapv %d", lawI);
        bits (mn);
        bits (mx);
        std::printf (" %d", targetUnit);
        bits (v);
        std::printf (" %d", unit);
        bitsF (mapValue (t, v, units[unit]));
        std::printf ("\n");
    }
    for (int i = 0; i < sigCases; ++i)
    {
        static const double beats[] = { -1.0, 0.0, 1e-9, 2e-9 };
        const double beat = r.chance (0.3) ? beats[r.integer (0, 3)] : r.uniform (0.0, 20.0);
        static const int dens[] = { -3, 0, 1, 2, 3, 4, 5, 6, 8, 12, 16, 24 };
        const int num = r.integer (-2, 35);
        const int den = r.chance (0.5) ? dens[r.integer (0, 11)] : r.integer (-5, 20);
        const bool init = signatureInitial (beat, num, den);
        std::printf ("siginit");
        bits (beat);
        std::printf (" %d %d %d %d %d\n", num, den, init ? 1 : 0, init ? num : 0, init ? den : 0);
    }
    return 0;
}
