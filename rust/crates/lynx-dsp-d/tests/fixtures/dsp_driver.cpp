// Small C++ oracle driver for the header-only DSP ports in LYNX SHARE.
// Prints fixture lines: name|tolerance|basis|stride|f32 bits (hex)
#include <array>
#include <cmath>
#include <complex>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

namespace lynx::pocket
{
std::string multiFxParamText (int param, float v);
const char* multiFxAxisName (int kind, bool yAxis) noexcept;
std::string reverbClassicParamText (int param, float v);
std::string reverb2ParamText (int param, float v);
std::string reverbParamText (int param, float v);
} // namespace lynx::pocket

#include "core/FruityPhaser.h"

#include "core/ApexLimiter.h"
#include "core/Effects.h"
#include "core/MixSuite.h"
#include "core/ChorusFx.h"
#include "core/ConvolverFx.h"
#include "core/ChannelMiscFx.h"
#include "core/Crossfader.h"
#include "core/DelphiMath.h"
#include "core/FastMath.h"
#include "core/IlFxKit.h"
#include "core/FixedBlock.h"
#include "core/HostSlide.h"
#include "core/IldspMath.h"
#include "core/LayoutStyle.h"
#include "core/HalfBandBlock.h"
#include "core/MeterScale.h"
#include "core/MinPhaseBand.h"
#include "core/ParametricEqFl.h"
#include "core/PeakShapes.h"
#include "core/PlateReverb.h"
#include "core/SoftClip.h"
#include "core/SpaceVerb.h"
#include "core/PoiZone.h"
#include "core/Song.h"
#include "core/SpectralCore.h"
#include "core/VitaminLaw.h"
#include "core/MeterBallistics.h"

namespace
{
std::vector<float> probe(int n)
{
    std::vector<float> v;
    float x = 0.0f;
    for (int i = 0; i < n; ++i)
    {
        x = x * 0.9f + (float) (i % 17 - 8) * 0.03f;
        v.push_back(x);
    }
    return v;
}

std::vector<float> probeR(int n)
{
    std::vector<float> v;
    float x = 0.1f;
    for (int i = 0; i < n; ++i)
    {
        x = x * 0.8f + (float) (i % 13 - 6) * 0.02f;
        v.push_back(x);
    }
    return v;
}

// Same encoding as push_text in tests/parity.rs: length, then byte values.
void pushText(std::vector<float>& out, const std::string& text)
{
    out.push_back((float) text.size());
    for (unsigned char c : text)
        out.push_back((float) c);
}

void emit(const char* name, const std::vector<float>& v, float tol = 0.0f, const char* basis = "cpp", int stride = 1)
{
    std::printf("%s|%g|%s|%d|", name, (double) tol, basis, stride);
    for (std::size_t i = 0; i < v.size(); ++i)
    {
        std::uint32_t u;
        std::memcpy(&u, &v[i], 4);
        std::printf("%s%08x", i ? "," : "", u);
    }
    std::printf("\n");
}
} // namespace

int main()
{
    // soft clip
    {
        auto x = probe(256);
        for (auto& s : x)
            s = s * 3.0f;
        auto a = x;
        lynx::clipOvers(a.data(), (int) a.size());
        auto b = x;
        lynx::legacySoftClip(b.data(), (int) b.size());
        std::vector<float> out = a;
        out.insert(out.end(), b.begin(), b.end());
        emit("dsp.soft_clip", out, 1e-6f);
    }

    // fast math
    {
        std::vector<float> out;
        for (int i = 0; i < 64; ++i)
        {
            const float f = (float) i * 0.031f - 0.9f;
            const double d = (double) i * 0.017 - 0.5;
            out.push_back(lynx::fastmath::expf(f));
            out.push_back(lynx::fastmath::tanh(f));
            out.push_back((float) lynx::fastmath::exp2(d));
            out.push_back((float) lynx::fastmath::exp(d));
            out.push_back((float) lynx::fastmath::log2(0.1 + (double) i * 0.07));
            out.push_back((float) lynx::fastmath::log10(0.1 + (double) i * 0.07));
            out.push_back((float) lynx::fastmath::log(0.1 + (double) i * 0.07));
            out.push_back((float) lynx::fastmath::sin2pi(d));
            out.push_back((float) lynx::fastmath::pow(0.1 + (double) i * 0.07, d));
        }
        emit("dsp.fast_math", out, 1e-6f);
    }

    // Delphi run-time math (dmath)
    {
        std::vector<float> out;
        for (int i = 0; i < 64; ++i)
        {
            const double x = (double) i * 0.031 - 0.9;
            const double b = 0.1 + (double) i * 0.07;
            out.push_back((float) lynx::dmath::exp(x));
            out.push_back((float) lynx::dmath::ln(b));
            double s = 0, c = 0;
            lynx::dmath::sinCos(x, s, c);
            out.push_back((float) s);
            out.push_back((float) c);
            out.push_back((float) lynx::dmath::sin(x));
            out.push_back((float) lynx::dmath::cos(x));
            out.push_back((float) lynx::dmath::expm1(x * 0.25));
            out.push_back((float) lynx::dmath::intPower(0.9 + (double) i * 0.01, i - 5));
            out.push_back((float) lynx::dmath::power(b, x));
            out.push_back((float) lynx::dmath::sinh(x));
            out.push_back((float) lynx::dmath::tanh(x));
        }
        emit("dsp.delphi_math", out, 1e-6f);
    }

    // IL shared kit: CRT float math and the cookbook biquad
    {
        std::vector<float> out;
        for (int i = 0; i < 64; ++i)
        {
            const float x = (float) i * 0.031f - 0.9f;
            const float y = (float) i * 0.017f - 0.5f;
            out.push_back(lynx::ilfx::powfCrt(0.2f + std::fabs(x), y));
            out.push_back(lynx::ilfx::expfCrt(x));
            out.push_back(lynx::ilfx::sinfCrt(x * 3.0f));
            out.push_back(lynx::ilfx::cosfCrt(x * 3.0f));
            out.push_back(lynx::ilfx::tanfCrt(x * 0.5f));
            float s = 0, c = 0;
            lynx::ilfx::sinCosK(x, s, c);
            out.push_back(s);
            out.push_back(c);
        }
        lynx::ilfx::LpBiquadT<lynx::ilfx::PlainCrt> bq;
        bq.design(1000.0f, 0.7f, 48000.0f);
        for (float v : probe(64))
            out.push_back(bq.tick(v));
        emit("dspb.il_fx_kit", out, 1e-6f);
    }

    // crossfader
    {
        std::vector<float> out;
        for (int c = 0; c < lynx::crossfader::curveCount; ++c)
            for (int i = 0; i <= 16; ++i)
                out.push_back(lynx::crossfader::curveGain(c, (float) i / 16.0f));
        for (int i = 0; i <= 16; ++i)
        {
            const float p = (float) i / 8.0f - 1.0f;
            out.push_back(lynx::crossfader::fractionFor(lynx::CrossfadeAssign::a, p));
            out.push_back(lynx::crossfader::fractionFor(lynx::CrossfadeAssign::b, p));
            out.push_back(lynx::crossfader::gain(2, lynx::CrossfadeAssign::a, p));
            out.push_back(lynx::crossfader::gain(2, lynx::CrossfadeAssign::b, p));
        }
        for (int i = 0; i <= 16; ++i)
        {
            const float p = (float) i / 8.0f - 1.0f;
            out.push_back(lynx::crossfader::valueOf(p));
            out.push_back(lynx::crossfader::positionOf((float) i / 16.0f));
        }
        emit("dsp.crossfader", out, 0.0f);
    }

    // meter scale
    {
        std::vector<float> out;
        const lynx::meterscale::Law laws[3] = {lynx::meterscale::Law::straight, lynx::meterscale::Law::flNormal, lynx::meterscale::Law::flAlternate};
        for (auto law : laws)
            for (int i = 0; i <= 16; ++i)
            {
                const float pos = (float) i / 16.0f;
                out.push_back(lynx::meterscale::dbAtPosition(pos, law));
                out.push_back(lynx::meterscale::positionOfDb(-60.0f + (float) i * 4.0f, law));
            }
        emit("dsp.meter_scale", out, 1e-6f);
    }

    // peak shapes
    {
        std::vector<float> out;
        for (int id = 1; id <= lynx::peakshapes::count; ++id)
            for (int i = 0; i < 16; ++i)
                out.push_back((float) lynx::peakshapes::wave(id, (double) i / 16.0, 32));
        emit("dsp.peak_shapes", out, 1e-6f);
    }

    // half band
    {
        struct HBStage
        {
            int taps = 0, centreDelay = 0, upPos = 0, downPos = 0;
            std::array<float, 64> coef {};
            std::array<float, 128> upHist {}, evenHist {}, oddHist {};
        } s;
        s.taps = 5;
        s.centreDelay = 1;
        s.coef = {0.25f, 0.5f, 0.5f, 0.5f, 0.25f};
        const auto in = probe(64);
        std::vector<float> up(128), down(64);
        lynx::halfband::upBlock(s, in.data(), 64, up.data());
        lynx::halfband::downBlock(s, up.data(), 64, down.data());
        std::vector<float> out = up;
        out.insert(out.end(), down.begin(), down.end());
        emit("dsp.half_band", out, 0.0f);
    }

    // fixed block
    {
        lynx::FixedBlock fb(64, 2);
        auto l = probe(256), r = probeR(256);
        float* io[2] = {l.data(), r.data()};
        fb.run(io, 256, true, [](float* const* ch, int block) {
            for (int c = 0; c < 2; ++c)
                for (int i = 0; i < block; ++i)
                    ch[c][i] = ch[c][i] * 0.5f + 0.1f * (float) (c + 1);
        });
        std::vector<float> out;
        for (int i = 0; i < 256; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.fixed_block", out, 0.0f);
    }

    // spectral FFT
    {
        lynx::spectral::Fft fft;
        fft.prepare(64);
        const auto in = probe(64);
        std::array<lynx::spectral::cpx, 64> a;
        for (int i = 0; i < 64; ++i)
            a[(std::size_t) i] = lynx::spectral::cpx(in[(std::size_t) i], 0.0f);
        fft.run(a.data(), false);
        std::vector<float> out;
        for (auto& c : a)
        {
            out.push_back(c.real());
            out.push_back(c.imag());
        }
        emit("dsp.spectral_fft_cpp", out, 1e-6f);
    }

    // min phase band
    {
        lynx::minphase::Band band;
        band.design(200.0, 4000.0, 2, 1.0);
        std::vector<float> out;
        for (float x : probe(256))
            out.push_back((float) band.process((double) x));
        emit("dsp.minphase_band", out, 1e-6f);
    }

    // plate reverb
    {
        lynx::PlateReverb p;
        for (int i = 0; i < 12; ++i)
            p.L[(std::size_t) i] = lynx::PlateReverb::lines[i] + 3;
        p.tl = {266, 2974, 1913, 2496, 1690, 187, 1566};
        p.tr = {353, 3627, 1728, 3173, 1811, 335, 621};
        p.cHc = 0.5f;
        p.cLc = 0.2f;
        p.cDamp = 0.4f;
        p.cIn = 0.5f;
        p.c1 = 0.5f;
        p.c2 = 0.5f;
        p.g = 0.8f;
        p.c48 = 0.6f;
        p.c44 = 0.5f;
        p.allocate(64);
        const auto x = probe(512);
        std::vector<float> l(512), r(512);
        p.process(x.data(), l.data(), r.data(), 512);
        std::vector<float> out;
        for (int i = 0; i < 512; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.plate_reverb", out, 0.0f);
        emit("dspb.plate_reverb", out, 0.0f);
    }

    // STFT
    {
        lynx::spectral::Stft st;
        st.prepare(64);
        auto l = probe(256), r = probeR(256);
        st.process(l.data(), r.data(), 256, [](lynx::spectral::cpx* sl, lynx::spectral::cpx* sr) {
            const int bins = 33;
            for (int i = 0; i < bins; ++i)
            {
                sl[i] *= 0.5f;
                sr[i] *= 0.5f;
            }
        });
        std::vector<float> out;
        for (int i = 0; i < 256; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.stft", out, 1e-6f);
    }

    // ildsp math
    {
        std::vector<float> out;
        for (int i = 0; i < 64; ++i)
        {
            const double x = (double) i * 0.03 - 0.4;
            out.push_back((float) lynx::ildsp::sinPoly(x, false));
            out.push_back((float) lynx::ildsp::cosPoly(x, false, false));
            out.push_back((float) lynx::ildsp::tanPoly(x, false));
            int n = 0, er = 0;
            out.push_back((float) lynx::ildsp::reduceNf(std::abs(x), n, er));
            out.push_back((float) n);
            out.push_back((float) er);
            out.push_back(lynx::ildsp::d2f(x));
            out.push_back((float) lynx::ildsp::cvtD2I(x * 10.0));
            out.push_back((float) lynx::ildsp::cvttD2I(x * 10.0));
            out.push_back((float) lynx::ildsp::powExpTail(x, false));
            out.push_back((float) lynx::ildsp::powExpTail(x, true));
            out.push_back((float) lynx::ildsp::sinPoly(x, true));
            out.push_back((float) lynx::ildsp::cosPoly(x, true, true));
            out.push_back((float) lynx::ildsp::tanPoly(x, true));
        }
        emit("dsp.ildsp_math", out, 0.0f);
    }

    // layout style
    {
        std::vector<float> out;
        for (auto s : {lynx::layoutstyle::Style::pattern, lynx::layoutstyle::Style::clipLaunch, lynx::layoutstyle::Style::simple})
        {
            out.push_back((float) lynx::layoutstyle::comboId(s));
            out.push_back(lynx::layoutstyle::legacyClipLaunchFlag(s) ? 1.0f : 0.0f);
            out.push_back((float) (int) lynx::layoutstyle::fromId(lynx::layoutstyle::id(s)));
            out.push_back((float) (int) lynx::layoutstyle::fromComboId(lynx::layoutstyle::comboId(s)));
        }
        emit("dsp.layout_style", out, 0.0f);
    }

    // channel misc: the time-knob scale and the chord map reader
    {
        std::vector<float> out;
        for (int v : {0, 1, 64, 256, 512, 1024, 2048, 4096})
            out.push_back((float) lynx::channelmisc::flTimeKnobBeats(v));
        for (double b : {0.0, 0.25, 1.0, 3.5, 12.0})
            out.push_back((float) lynx::channelmisc::flTimeKnobValue(b));
        const std::string map = "header\nMajor, maj, 0, 4, 7\nMinor, min, 0, 3, 7\nSus4, sus4, 0, 5, 7\nbad, bad, x\n";
        for (int i : {0, 1, 2, 3, 4})
        {
            const auto chord = lynx::channelmisc::chordFromFlMap(map, i);
            out.push_back((float) chord.size());
            for (int x : chord)
                out.push_back((float) x);
        }
        emit("fx.channel_misc", out, 0.0f);
    }

    // host slide
    {
        lynx::HostSlide h;
        auto& g = lynx::HostSlide::pendingGlide();
        g = lynx::HostSlide::GlideIn {100.0f, 480.0f, false};
        lynx::HostSlide::pendingSteps() = lynx::HostSlide::Steps {};
        h.anchor(0.0f, 1.0f);
        std::vector<float> out;
        for (int i = 0; i < 64; ++i)
            out.push_back(h.advance(8.0f));
        g = lynx::HostSlide::GlideIn {};
        emit("dspb.host_slide", out, 0.0f);
    }

    // chorus engines
    {
        const auto l = probe(256), r = probeR(256);
        std::vector<float> in(512), out(512);
        for (int i = 0; i < 256; ++i)
        {
            in[(std::size_t) (2 * i)] = l[(std::size_t) i];
            in[(std::size_t) (2 * i + 1)] = r[(std::size_t) i];
        }
        {
            lynx::fruitychorusfx::Engine e;
            e.setRate(48000);
            for (int i = 0; i < 8; ++i)
                e.setParam(i, 512);
            e.render(in.data(), out.data(), 256);
            emit("fx.chorus_fruity", out, 1e-6f);
        }
        {
            lynx::hyperchorusfx::Engine e(1);
            e.setRate(48000.0);
            for (int i = 0; i < 8; ++i)
                e.setParam(i, 0.4f);
            e.render(in.data(), out.data(), 256);
            emit("fx.hyper_chorus", out, 1e-6f);
        }
        {
            lynx::vintagechorusfx::Engine e(1);
            e.setRate(48000.0);
            for (int i = 0; i < 8; ++i)
                e.setParam(i, 0.4f);
            e.render(in.data(), out.data(), 256, 120.0, 0.0, true);
            emit("fx.vintage_chorus", out, 1e-6f);
        }
    }

    // apex limiter (default parameters)
    {
        auto e = lynx::apex::make();
        e->prepare(48000.0);
        lynx::EffectParams p {};
        const auto& info = lynx::apex::info();
        for (std::size_t i = 0; i < info.params.size() && i < p.size(); ++i)
            p[i] = info.params[i].defaultValue;
        auto l = probe(512), r = probeR(512);
        e->process(l.data(), r.data(), 512, p, 120.0);
        std::vector<float> out;
        for (int i = 0; i < 512; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.apex_limiter", out, 1e-6f);
    }

    // poi-zone synth and plugin slots through the public reference renderer
    {
        const auto state = lynx::poizoneDefaultState();
        {
            lynx::poizone::RefNote nt;
            nt.release = 400;
            const auto out = lynx::poizone::renderReference(state, {nt}, 48000.0, 512, 128, 120.0, 64, true);
            emit("dspb.poi_zone", std::vector<float>(out.begin(), out.begin() + 256), 1e-6f);
        }
        {
            lynx::poizone::RefNote nt;
            nt.initVol = 1.0;
            nt.finalVol = 0.9;
            nt.finalPan = -0.3;
            nt.pitchCents = 10.0;
            const auto out = lynx::poizone::renderReference(state, {nt}, 48000.0, 512, 128, 120.0, 64, true);
            emit("dspb.poi_plugin", std::vector<float>(out.begin(), out.begin() + 256), 1e-6f);
        }
    }

    // space reverb (default settings, probe pair through both channels)
    {
        lynx::spaceverb::Engine e;
        e.prepare(48000.0);
        e.set(lynx::spaceverb::Settings {});
        auto l = probe(512), r = probeR(512);
        e.process(l.data(), r.data(), 512);
        std::vector<float> out;
        for (int i = 0; i < 512; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.space_verb", out, 1e-6f);
    }

    // fruity convolver engine (probe pair as the kernel and as the input)
    {
        lynx::convolver::Engine e;
        lynx::convolver::Kernel k;
        k.l = probe(256);
        k.r = probeR(256);
        k.tail = 256;
        e.setRate(48000);
        e.setKernel(k);
        e.setParams({500, 700, 200, -300});
        e.reset(false);
        auto l = probe(256), r = probeR(256);
        e.process(l.data(), r.data(), 256);
        std::vector<float> out;
        for (int i = 0; i < 256; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("fx.convolver", out, 1e-6f);
    }

    // FL parametric EQ (one peaking band, as in the port's own test settings)
    {
        lynx::peqfl::Engine e;
        e.prepare(48000.0);
        lynx::peqfl::Settings s;
        s.type[0] = 6;
        s.freq[0] = 37085;
        s.width[0] = 16384;
        s.gain[0] = 600;
        e.set(s);
        auto l = probe(512), r = probeR(512);
        e.process(l.data(), r.data(), 512);
        std::vector<float> out;
        for (int i = 0; i < 512; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.parametric_eq_fl", out, 1e-6f);
    }

    // vitamin harmonic enhancer (engine)
    {
        lynx::vitamin::Engine e;
        e.prepare(48000.0);
        lynx::vitamin::Settings st;
        st.crossHz[0] = 90.0; st.crossHz[1] = 500.0; st.crossHz[2] = 2594.0; st.crossHz[3] = 9310.0;
        st.bandGainDb[0] = 2.0; st.bandGainDb[1] = -3.0; st.bandGainDb[2] = 4.0; st.bandGainDb[3] = -6.0; st.bandGainDb[4] = 1.5;
        st.directDb = -6.0; st.inDb = 0.0; st.outDb = 0.0;
        auto l = probe(256), r = probeR(256);
        e.process(l.data(), r.data(), 256, st);
        std::vector<float> out = l;
        out.insert(out.end(), r.begin(), r.end());
        emit("dsp.vitamin_law", out, 1e-6f);
    }

    // meter ballistics (pure logic)
    {
        std::vector<float> out;
        lynx::meters::PeakHold m;
        const float peaks[] = {0.0f, 0.2f, 0.9f, 0.5f, 0.1f, 0.0f, 0.0f, 0.0f, 1.2f, 0.0f};
        for (float p : peaks)
        {
            m.tick(p);
            out.push_back(m.level);
            out.push_back(m.peak);
            out.push_back((float) m.holdLeft);
            out.push_back(m.clipped ? 1.0f : 0.0f);
        }
        lynx::meters::PeakHold a;
        a.advance(0.8f, 33.3);
        out.push_back(a.level); out.push_back(a.peak); out.push_back((float) a.holdMsLeft);
        a.advance(0.1f, 33.3);
        out.push_back(a.level); out.push_back(a.peak); out.push_back((float) a.holdMsLeft);
        a.advance(0.0f, 3000.0);
        out.push_back(a.level); out.push_back(a.peak); out.push_back((float) a.holdMsLeft);
        lynx::meters::PeakHold f;
        f.advanceFl(1.0f, 16.0);
        out.push_back(f.level); out.push_back(f.peak); out.push_back((float) f.heldMs);
        f.advanceFl(0.0f, 3000.0);
        out.push_back(f.level); out.push_back(f.peak); out.push_back((float) f.heldMs);
        f.advanceFl(0.0f, 2000.0);
        out.push_back(f.level); out.push_back(f.peak); out.push_back((float) f.heldMs);
        for (double ms : {0.0, 1000.0, 2600.0, 3000.0, 4000.0, 6000.0})
            out.push_back((float) lynx::meters::flPeakFallDb(ms));
        lynx::meters::PeakHold r;
        r.tick(1.5f);
        out.push_back(r.clipped ? 1.0f : 0.0f);
        r.resetClip();
        out.push_back(r.clipped ? 1.0f : 0.0f);
        out.push_back(r.peak);
        out.push_back((float) r.holdLeft);
        emit("dsp.meter_ballistics", out, 0.0f);
    }

    // crossfader table probe
    {
        std::vector<float> out;
        for (const auto& row : lynx::crossfader::crossfaderTable)
            for (int i = 0; i < lynx::crossfader::crossfaderTableSize; i += 32)
                out.push_back(row[(std::size_t) i]);
        emit("tables.crossfader", out, 0.0f);
    }

    // MixSuite / Pocket engines through the public effect factories. The Rust
    // cases in tests/parity.rs use the same parameters and the same probe pair.
    {
        auto run = [](const char* name, lynx::EffectKind kind, bool defaults) {
            lynx::EffectParams p {};
            if (defaults)
            {
                const auto& info = lynx::effectInfo(kind);
                for (std::size_t i = 0; i < info.params.size() && i < p.size(); ++i)
                    p[i] = info.params[i].defaultValue;
            }
            else
            {
                for (auto& x : p)
                    x = 0.5f;
            }
            auto e = lynx::makeEffect(kind);
            e->prepare(48000.0);
            auto l = probe(256), r = probeR(256);
            e->process(l.data(), r.data(), 256, p, 120.0);
            std::vector<float> out;
            for (int i = 0; i < 256; ++i)
            {
                out.push_back(l[(std::size_t) i]);
                out.push_back(r[(std::size_t) i]);
            }
            emit(name, out, 1e-6f);
        };
        run("dsp.glow", lynx::EffectKind::glowLeveler, true);
        run("dsp.hush", lynx::EffectKind::hushDeEsser, true);
        run("dsp.fruity_multiband", lynx::EffectKind::fruityMultiband, true);
        run("dsp.dynamics_sentry", lynx::EffectKind::sentryGate, true);
        run("fx.pocket_fx_distortion", lynx::EffectKind::pocketDistortion, false);
        run("fx.pocket_fx_limiter_classic", lynx::EffectKind::pocketLimiterClassic, false);
        run("fx.pocket_fx_limiter", lynx::EffectKind::pocketLimiter, false);
        run("fx.pocket_fx_leveller", lynx::EffectKind::pocketLeveller, false);
        run("fx.pocket_fx_gate", lynx::EffectKind::pocketGate, false);
        run("fx.pocket_fx_trance_delay", lynx::EffectKind::pocketTranceDelay, false);
        run("fx.pocket_fx_tape_delay", lynx::EffectKind::pocketTapeDelay, false);
        run("fx.pocket_fx_a_autoduck", lynx::EffectKind::pocketAutoduck, false);
        run("fx.pocket_fx_a_chorus", lynx::EffectKind::pocketChorus, false);
        run("fx.pocket_fx_a_spacer", lynx::EffectKind::pocketSpacer, false);
        run("fx.pocket_fx_a_stereoizer", lynx::EffectKind::pocketStereoizer, false);
        run("fx.pocket_fx_b_wow_flutter", lynx::EffectKind::pocketWowFlutter, false);
        run("fx.pocket_fx_b_phaser", lynx::EffectKind::pocketPhaser, false);
        run("fx.pocket_fx_b_flanger", lynx::EffectKind::pocketFlanger, false);
        run("fx.pocket_fx_b_tremolo", lynx::EffectKind::pocketTremolo, false);
        run("fx.pocket_fx_c_waveshaper", lynx::EffectKind::pocketWaveshaper, false);
        run("fx.pocket_fx_c_compressor", lynx::EffectKind::pocketCompressor, false);
        run("fx.pocket_fx_c_spreader", lynx::EffectKind::pocketSpreader, false);
        run("fx.pocket_fx_d_comb", lynx::EffectKind::pocketComb, false);
        run("fx.pocket_fx_d_multiband", lynx::EffectKind::pocketMultiband, false);
        run("fx.pocket_fx_d_tape_stop", lynx::EffectKind::pocketTapeStop, false);
        run("fx.pocket_fx_e_eq", lynx::EffectKind::pocketEq, false);
        run("fx.pocket_fx_e_graphic_eq", lynx::EffectKind::pocketGraphicEq, false);
        run("fx.pocket_fx_e_filter", lynx::EffectKind::pocketFilter, false);
    }

    // Aether with its default parameters (the constructor takes them).
    {
        lynx::EffectParams p {};
        const auto& info = lynx::effectInfo(lynx::EffectKind::aether);
        for (std::size_t i = 0; i < info.params.size() && i < p.size(); ++i)
            p[i] = info.params[i].defaultValue;
        auto e = lynx::mixsuite::makeAether(&p);
        e->prepare(48000.0);
        auto l = probe(256), r = probeR(256);
        e->process(l.data(), r.data(), 256, p, 120.0);
        std::vector<float> out;
        for (int i = 0; i < 256; ++i)
        {
            out.push_back(l[(std::size_t) i]);
            out.push_back(r[(std::size_t) i]);
        }
        emit("dsp.aether", out, 1e-6f);
    }

    // Pocket MultiFX parameter texts (PocketMultiFx.cpp)
    {
        std::vector<float> out;
        const float values[] { 0.0f, 0.25f, 0.333332986f, 0.5f, 0.75f, 1.0f };
        const int params[] { 0, 1, 2, 3, 4, 5, 7 };
        for (int p : params)
            for (float v : values)
                pushText(out, lynx::pocket::multiFxParamText(p, v));
        const int kinds[] { -1, 0, 1, 2, 3, 4, 5, 6, 7, 9 };
        for (int k : kinds)
        {
            pushText(out, lynx::pocket::multiFxAxisName(k, false));
            pushText(out, lynx::pocket::multiFxAxisName(k, true));
        }
        emit("fx.pocket_multi_fx", out, 0.0f);
    }

    // Pocket Reverb parameter texts (PocketReverb.cpp)
    {
        std::vector<float> out;
        const float values[] { 0.0f, 0.25f, 0.5f, 0.75f, 1.0f };
        for (float v : values)
        {
            for (int p = 0; p < 20; ++p)
                pushText(out, lynx::pocket::reverbClassicParamText(p, v));
            for (int p = 0; p < 19; ++p)
                pushText(out, lynx::pocket::reverb2ParamText(p, v));
            for (int p = 0; p < 13; ++p)
                pushText(out, lynx::pocket::reverbParamText(p, v));
        }
        emit("fx.pocket_reverb", out, 0.0f);
    }

    // Fruity Phaser parameter texts (FruityPhaser.cpp)
    {
        namespace pf = lynx::phaserfx;
        std::vector<float> out;
        for (int v : pf::defaults)
            out.push_back((float) v);
        for (int v : pf::rawMax)
            out.push_back((float) v);
        out.push_back((float) pf::params);
        out.push_back((float) pf::maxStages);
        const int params[] { -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9 };
        const float values[] { 0.0f, 0.25f, 0.5f, 0.75f, 1.0f };
        for (int p : params)
            for (float v : values)
                pushText(out, pf::paramText(p, v));
        const float sweeps[] { 0.0f, 0.125f, 0.25f, 0.5f, 0.75f, 0.875f, 1.0f };
        for (float v : sweeps)
        {
            out.push_back(pf::sweepHz(v, false));
            out.push_back(pf::sweepHz(v, true));
            pushText(out, pf::sweepText(v, false));
            pushText(out, pf::sweepText(v, true));
        }
        emit("fx.phaserfx", out, 0.0f);
    }
    return 0;
}
