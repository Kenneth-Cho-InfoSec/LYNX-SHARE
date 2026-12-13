// Dumps the effect registry data from the C++ source of truth.
//
// Build from the repository root (the .a is a Release build of src/):
//   c++ -std=c++20 -O2 -I src -I third_party/sse2neon \
//       rust/crates/lynx-effect-registry/generator/effect_dump.cpp \
//       -o /tmp/effect_dump build-cpp/liblynx_core.a build-cpp/libpocketpy.a \
//       build-cpp/liblynx_ysfx.a build-cpp/libmonocypher.a build-cpp/liblibxmp_lite.a \
//       build-cpp/liblame_encoder.a build-cpp/libwavpack_decoder.a \
//       build-cpp/libvorbis_decoder.a -ldl -lpthread
//   /tmp/effect_dump > rust/crates/lynx-effect-registry/generator/effect_dump.txt
//
// Output:
//   KIND   <index> <name> <param count>
//   PARAM  <index> <name> <default %.9g> <default f32 bits>
//   HIDDEN <index> <name>                 hiddenEffectParamName (panel controls only)
//   FMT    <index> <v> <text>             formatEffectParam at v = 0, .25, .5, .75, 1
//   SLOT   <index> <key> <value>          makeEffectSlot: non-default params / state
//   SAVED  <kind index> <savedCount>      savedEffectParamCount for two slots
//   MIDI   <kind index> <in> <set>        effectMidiInPort / setEffectMidiInPort
//   UPGRADE <kind index> <savedCount> <changed param indices>
#include "core/Effects.h"
#include "core/Song.h"

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>

using namespace lynx;

static std::uint32_t bitsOf (float v)
{
    std::uint32_t bits;
    std::memcpy (&bits, &v, sizeof bits);
    return bits;
}

static void printEscaped (const std::string& text)
{
    for (char c : text)
    {
        if (c == '\\')
            std::printf ("\\\\");
        else if (c == '\n')
            std::printf ("\\n");
        else
            std::printf ("%c", c);
    }
}

int main()
{
    const int last = (int) lastEffectKind;
    for (int k = 0; k <= last; ++k)
    {
        const auto kind = (EffectKind) k;
        const EffectInfo& info = effectInfo (kind);
        std::printf ("KIND %d %s %zu\n", k, info.name, info.params.size());
        for (std::size_t i = 0; i < info.params.size(); ++i)
            std::printf ("PARAM %zu %s %.9g %08x\n", i, info.params[i].name,
                         (double) info.params[i].defaultValue, bitsOf (info.params[i].defaultValue));
        for (int i = 0; i < maxEffectParams; ++i)
            if (const char* hn = hiddenEffectParamName (kind, i))
                std::printf ("HIDDEN %d %s\n", i, hn);
        for (int i = 0; i < (int) info.params.size(); ++i)
            for (float v : { 0.0f, 0.25f, 0.5f, 0.75f, 1.0f })
            {
                std::printf ("FMT %d %.9g ", i, (double) v);
                printEscaped (formatEffectParam (kind, i, v, 120.0));
                std::printf ("\n");
            }

        // makeEffectSlot: the parameters it writes (the default of every named param is
        // already in PARAM lines, so print all non-zero params) and the state it creates.
        {
            const EffectSlot slot = makeEffectSlot (kind);
            for (int i = 0; i < maxEffectParams; ++i)
                if (slot.params[(std::size_t) i] != 0.0f)
                    std::printf ("SLOT %d %d %08x\n", k, i, bitsOf (slot.params[(std::size_t) i]));
            std::printf ("SLOT %d patcherWires %zu\n", k, slot.patcher.wires.size());
            std::printf ("SLOT %d stateBytes %zu\n", k, slot.state.size());
        }

        // savedEffectParamCount: a fresh slot and one with a late parameter set.
        {
            const EffectSlot fresh = makeEffectSlot (kind);
            std::printf ("SAVED %d fresh %zu\n", k, savedEffectParamCount (fresh));
            EffectSlot late = makeEffectSlot (kind);
            late.params[(std::size_t) maxEffectParams - 1] = 0.5f;
            std::printf ("SAVED %d late %zu\n", k, savedEffectParamCount (late));
        }

        // MIDI port routing.
        {
            EffectSlot slot = makeEffectSlot (kind);
            slot.plugin.midiInPort = 5;
            slot.params[43] = 1.0f;
            slot.params[42] = 0.5f;
            std::printf ("MIDI %d in %d\n", k, effectMidiInPort (slot));
            setEffectMidiInPort (slot, 7);
            std::printf ("MIDI %d set %d %d %08x\n", k, effectMidiInPort (slot),
                         (int) (slot.params[43] * 2.0f), bitsOf (slot.params[42]));
            setEffectMidiInPort (slot, -1);
            std::printf ("MIDI %d none %d %08x\n", k, effectMidiInPort (slot), bitsOf (slot.params[42]));
        }

        // upgradeLoadedEffectParams: every saved count, from a slot holding 0.5 everywhere.
        for (int saved = 0; saved <= maxEffectParams + 1; ++saved)
        {
            EffectSlot slot;
            slot.kind = kind;
            for (auto& p : slot.params)
                p = 0.5f;
            upgradeLoadedEffectParams (slot, (std::size_t) saved);
            std::printf ("UPGRADE %d %d", k, saved);
            for (int i = 0; i < maxEffectParams; ++i)
                if (slot.params[(std::size_t) i] != 0.5f)
                    std::printf (" %d:%08x", i, bitsOf (slot.params[(std::size_t) i]));
            std::printf ("\n");
        }
    }
    std::printf ("LAST %d\n", last);
    return 0;
}
