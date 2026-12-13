#!/usr/bin/env python3
# Generates src/lib.rs from generator/effect_dump.txt (see effect_dump.cpp next to this script).
#
# Derived per parameter (from the FMT samples at v = 0, .25, .5, .75, 1, all at bpm = 120):
#   min / max : the numbers formatted at v = 0 / v = 1 when every sample is <prefix><number><suffix>
#               with the same prefix and suffix; None otherwise (enum and composite texts).
#   step      : the displayed step in real units -- 10^-decimals for decimal formats, 1.0 for integer
#               formats, 0.0 for non-numeric (enum/composite) parameters.
#   unit      : the shared suffix, trimmed; "" for non-numeric parameters.
#   fmt       : the five oracle texts, kept verbatim (format_effect_param interpolates numbers between
#               them and uses the nearest text for enum/composite parameters).
#
# Also derived: makeEffectSlot overrides (SLOT lines differing from the named defaults, plus every
# non-zero hidden index), upgradeLoadedEffectParams rules (UPGRADE lines: index, highest savedCount
# it is still zeroed/set at, value), hidden indices (SLOT/UPGRADE/HIDDEN evidence plus the hand-ported
# Compressor and Crest ranges from Effects.h / DynamicsSuite.h), and checkpoint checksums (FNV-1a 64
# over name, default/min/max/step bits, unit and fmt texts).
import re, struct, sys

HERE = __file__.rpartition('/')[0] or '.'
DUMP = HERE + '/effect_dump.txt'
OUT = HERE + '/../src/lib.rs'
MIXER = HERE + '/../../lynx-core/src/song/mixer.rs'

NUM = re.compile(r'^(.*?)([+-]?\d+(?:\.\d+)?)(.*)$', re.S)

def f32(x):
    return struct.unpack('<f', struct.pack('<f', float(x)))[0]

def bits(x):
    return struct.pack('<I', struct.unpack('<I', struct.pack('<f', x))[0])

def parse_fmt(texts):
    """(is_numeric, template_prefix, template_suffix, values, decimals) or (False,)*5."""
    parts = []
    for t in texts:
        m = NUM.match(t)
        if not m:
            return (False, '', '', [], 0)
        parts.append(m.groups())
    if len({(p[0], p[2]) for p in parts}) != 1:
        return (False, '', '', [], 0)
    try:
        vals = [f32(float(p[1])) for p in parts]
    except ValueError:
        return (False, '', '', [], 0)
    dec = 0
    for p in parts:
        tok = p[1].lstrip('+-')
        if '.' in tok:
            dec = max(dec, len(tok.split('.')[1]))
    return (True, parts[0][0], parts[0][2], vals, dec)

# ---- parse the dump -------------------------------------------------------
kinds, params, fmt, hidden_panel = [], {}, {}, {}
slot_vals, slot_state_len, slot_wires = {}, {}, {}
upgrade = {}   # kind_idx -> param_idx -> {saved: value_bits}
cur = None
last = None
for line in open(DUMP, encoding='utf-8'):
    line = line.rstrip('\n')
    f = line.split()
    if not f:
        continue
    if f[0] == 'KIND':
        cur = int(f[1]); count = int(f[-1])
        kinds.append((cur, line[len('KIND %d ' % cur):].rsplit(' ', 1)[0], count))
        params[cur] = []
    elif f[0] == 'PARAM':
        idx = int(f[1]); dec, b = f[-2], f[-1]
        name = line[len('PARAM %d ' % idx):].rsplit(' ', 2)[0]
        params[cur].append((name, dec, b))
    elif f[0] == 'HIDDEN':
        hidden_panel.setdefault(cur, []).append((int(f[1]), line[len('HIDDEN %d ' % int(f[1])):]))
    elif f[0] == 'FMT':
        idx = int(f[1]); v = f[2]
        text = line[len('FMT %d %s ' % (idx, v)):]
        text = text.replace('\\\\', '\\').replace('\\n', '\n')
        fmt.setdefault(cur, {}).setdefault(idx, {})[v] = text
    elif f[0] == 'SLOT':
        k = int(f[1])
        if f[2] == 'stateBytes':
            slot_state_len[k] = int(f[3])
        elif f[2] == 'patcherWires':
            slot_wires[k] = int(f[3])
        else:
            slot_vals.setdefault(k, {})[int(f[2])] = f[3]
    elif f[0] == 'UPGRADE':
        k, saved = int(f[1]), int(f[2])
        for tok in f[3:]:
            i, b = tok.split(':')
            upgrade.setdefault(k, {}).setdefault(int(i), {})[saved] = b
    elif f[0] == 'LAST':
        last = int(f[1])

SAMPLE_V = ['0', '0.25', '0.5', '0.75', '1']
assert last == len(kinds) - 1 == 155, (last, len(kinds))
for i, name, count in kinds:
    assert len(params[i]) == count
    for j in range(count):
        assert all(v in fmt[i][j] for v in SAMPLE_V), (i, j)

src = open(MIXER, encoding='utf-8').read()
m = re.search(r'pub enum EffectKind \{(.*?)\n\}', src, re.S)
variants = re.findall(r'^\s{4}([A-Z][A-Za-z0-9]*),', m.group(1), re.M)
assert len(variants) == len(kinds), (len(variants), len(kinds))

# ---- per-parameter derived metadata ---------------------------------------
FNV_OFFSET, FNV_PRIME, MASK = 0xcbf29ce484222325, 0x100000001b3, (1 << 64) - 1
def fnv(h, data):
    for b in data:
        h ^= b; h = (h * FNV_PRIME) & MASK
    return h

meta = {}  # (kind, param) -> (min, max, step, unit, texts, numeric, dec)
for ki, _name, count in kinds:
    for j in range(count):
        texts = [fmt[ki][j][v] for v in SAMPLE_V]
        numeric, _pre, suf, vals, dec = parse_fmt(texts)
        if numeric:
            mn, mx = vals[0], vals[-1]
            step = f32(10.0 ** -dec) if dec else 1.0
            unit = suf.strip()
        else:
            mn = mx = None; step = 0.0; unit = ''
        meta[(ki, j)] = (mn, mx, step, unit, texts)

def checksum(ki):
    h = fnv(FNV_OFFSET, kinds[ki][1].encode())
    for j, (pname, _dec, b) in enumerate(params[ki]):
        mn, mx, step, unit, texts = meta[(ki, j)]
        h = fnv(h, pname.encode()); h = fnv(h, b'\0')
        h = fnv(h, struct.pack('<I', int(b, 16)))
        h = fnv(h, bits(mn) if mn is not None else b'\xff\xff\xff\xff')
        h = fnv(h, bits(mx) if mx is not None else b'\xff\xff\xff\xff')
        h = fnv(h, bits(step))
        h = fnv(h, unit.encode()); h = fnv(h, b'\0')
        for t in texts:
            h = fnv(h, t.encode()); h = fnv(h, b'\0')
    return h

def lit(dec):
    if '.' not in dec and 'e' not in dec and 'E' not in dec:
        dec += '.0'
    return dec + 'f32'

def q(s):
    return '"%s"' % s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n')

def f32lit(x):
    # %.9g of the f32 value round-trips its bits.
    s = '%.9g' % f32(x)
    return lit(s)

# ---- slot overrides / upgrade rules / hidden indices ----------------------
def default_bits(ki, j):
    return params[ki][j][2] if j < len(params[ki]) else '00000000'

slot_overrides = []   # (kind_idx, param_idx, f32 value)
for ki in sorted(slot_vals):
    for j, b in sorted(slot_vals[ki].items()):
        if j >= len(params[ki]) or b != default_bits(ki, j):
            slot_overrides.append((ki, j, f32(struct.unpack('<f', struct.pack('<I', int(b, 16)))[0])))

upgrade_rules = []    # (kind_idx, param_idx, max_saved, f32 value)
for ki in sorted(upgrade):
    for j, by_saved in sorted(upgrade[ki].items()):
        vals = set(by_saved.values())
        assert len(vals) == 1, (ki, j, vals)
        max_saved = max(by_saved)
        assert set(by_saved) == set(range(max_saved + 1)), (ki, j)
        v = f32(struct.unpack('<f', struct.pack('<I', int(vals.pop(), 16)))[0])
        upgrade_rules.append((ki, j, max_saved, v))

hidden_idx = {ki: set() for ki, _n, _c in kinds}
for ki, j, _v in slot_overrides:
    if j >= kinds[ki][2]:
        hidden_idx[ki].add(j)
for ki, j, _ms, _v in upgrade_rules:
    if j >= kinds[ki][2]:
        hidden_idx[ki].add(j)
for ki, lst in hidden_panel.items():
    for j, _nm in lst:
        hidden_idx[ki].add(j)
# Hand-ported from the C++ constants (Effects.h compressor* ; DynamicsSuite.h crest busLaw/fetLaw):
# indices the oracle's makeEffectSlot/upgradeLoadedEffectParams never touch, so the dump cannot see them.
COMP = variants.index('Compressor'); CREST = variants.index('CrestCompressor')
hidden_idx[COMP] |= set(range(38, 44)) | {48, 49} | set(range(50, 66))
hidden_idx[CREST] |= {52, 53}

out = []
w = out.append
w('//! Port of the effect registry (`src/core/Effects.cpp` `effectInfo`) as data.')
w('//!')
w('//! Generated from the C++ oracle (`generator/effect_dump.cpp` linking `liblynx_core.a`);')
w('//! see `PORTING.md` and `generator/gen_registry.py`.')
w('//!')
w('//! Parameter values are 0..1 in the model (`EffectParamInfo`); `min`/`max`/`step`/`unit` are the')
w('//! real-world range derived from `formatEffectParam`\'s texts (see the generator).')
w('')
w('use lynx_core::song::mixer::EffectKind;')
w('use lynx_core::song::mixer::EffectSlot;')
w('')
w('/// The number of slot parameters (`maxEffectParams`).')
w('pub const MAX_EFFECT_PARAMS: usize = 192;')
w('')
w('/// One parameter of a built-in effect.')
w('#[derive(Clone, Copy, Debug, PartialEq)]')
w('pub struct ParamInfo {')
w('    pub name: &\'static str,')
w('    /// 0..1 default (`EffectParamInfo::defaultValue`).')
w('    pub default: f32,')
w('    /// Real-world value at 0 (`formatEffectParam`), `None` for enum/composite texts.')
w('    pub min: Option<f32>,')
w('    /// Real-world value at 1, `None` for enum/composite texts.')
w('    pub max: Option<f32>,')
w('    /// Displayed step in real units (10^-decimals, 1.0 for integer formats, 0.0 for enum/composite).')
w('    pub step: f32,')
w('    /// Unit suffix of the formatted text ("dB", "Hz", "%", ...), "" if none.')
w('    pub unit: &\'static str,')
w('    /// `formatEffectParam` at v = 0, .25, .5, .75, 1 (bpm 120), the oracle\'s verbatim texts.')
w('    pub fmt: [&\'static str; 5],')
w('}')
w('')
w('/// The name and parameters of one `EffectKind`.')
w('#[derive(Clone, Copy, Debug)]')
w('pub struct EffectInfo {')
w('    pub kind: EffectKind,')
w('    pub name: &\'static str,')
w('    pub params: &\'static [ParamInfo],')
w('}')
w('')
w('const fn p(name: &\'static str, default: f32, min: Option<f32>, max: Option<f32>, step: f32,')
w('           unit: &\'static str, fmt: [&\'static str; 5]) -> ParamInfo {')
w('    ParamInfo { name, default, min, max, step, unit, fmt }')
w('}')
w('')
w('/// The number of `EffectKind` variants (through `lastEffectKind`).')
w('pub const EFFECT_COUNT: usize = %d;' % len(kinds))
w('')
w('#[rustfmt::skip]')
w('static EFFECTS: [EffectInfo; EFFECT_COUNT] = [')
for ki, name, count in kinds:
    w('    EffectInfo { kind: EffectKind::%s, name: %s, params: &[' % (variants[ki], q(name)))
    for j, (pname, dec, _b) in enumerate(params[ki]):
        mn, mx, step, unit, texts = meta[(ki, j)]
        mn_s = 'Some(%s)' % f32lit(mn) if mn is not None else 'None'
        mx_s = 'Some(%s)' % f32lit(mx) if mx is not None else 'None'
        fmt_s = ', '.join(q(t) for t in texts)
        w('        p(%s, %s, %s, %s, %s, %s, [%s]),' % (q(pname), lit(dec), mn_s, mx_s, f32lit(step), q(unit), fmt_s))
    w('    ] },')
w('];')
w('')
w('/// Non-default parameters `makeEffectSlot` writes beyond the named defaults: (kind, index, value).')
w('#[rustfmt::skip]')
w('static SLOT_OVERRIDES: &[(EffectKind, usize, f32)] = &[')
for ki, j, v in slot_overrides:
    w('    (EffectKind::%s, %d, %s),' % (variants[ki], j, f32lit(v)))
w('];')
w('')
w('/// Length of the factory `state` a fresh slot of this kind carries (0 = none). The state bytes')
w('/// themselves (Gross Beat\'s factory bank, the Visualizer\'s default scene) are not ported.')
w('#[rustfmt::skip]')
w('static DEFAULT_STATE_LEN: &[(EffectKind, usize)] = &[')
for ki in sorted(slot_state_len):
    if slot_state_len[ki]:
        w('    (EffectKind::%s, %d),' % (variants[ki], slot_state_len[ki]))
w('];')
w('')
w('/// `upgradeLoadedEffectParams` rules: (kind, index, highest savedCount still upgraded, value).')
w('#[rustfmt::skip]')
w('static UPGRADE_RULES: &[(EffectKind, usize, usize, f32)] = &[')
for ki, j, ms, v in upgrade_rules:
    w('    (EffectKind::%s, %d, %d, %s),' % (variants[ki], j, ms, f32lit(v)))
w('];')
w('')
w('/// Hidden (state) parameter indices per kind: those evidenced by the oracle\'s `makeEffectSlot` /')
w('/// `upgradeLoadedEffectParams` / `hiddenEffectParamName`, plus the hand-ported Compressor and')
w('/// Crest ranges. Sorted; empty for kinds with none.')
w('#[rustfmt::skip]')
w('static HIDDEN_INDICES: &[(EffectKind, &[usize])] = &[')
for ki, _n, _c in kinds:
    if hidden_idx[ki]:
        w('    (EffectKind::%s, &[%s]),' % (variants[ki], ', '.join(str(i) for i in sorted(hidden_idx[ki]))))
w('];')
w('')
w('/// Hidden parameters that have a control on the effect\'s panel (`hiddenEffectParamName`).')
w('#[rustfmt::skip]')
w('static HIDDEN_WITH_CONTROL: &[(EffectKind, usize, &str)] = &[')
for ki in sorted(hidden_panel):
    for j, nm in hidden_panel[ki]:
        w('    (EffectKind::%s, %d, %s),' % (variants[ki], j, q(nm)))
w('];')
w('')
tail = open(HERE + '/template_tail.rs', encoding='utf-8').read()
checksums = '\n'.join('        (EffectKind::%s, 0x%016x),' % (variants[ki], checksum(ki)) for ki in range(len(kinds)))
assert '__CHECKSUMS__' in tail
out.append(tail.replace('__CHECKSUMS__', checksums))
open(OUT, 'w', encoding='utf-8').write('\n'.join(out) + '\n')
print('wrote', OUT, len(out), 'lines;', len(slot_overrides), 'slot overrides,', len(upgrade_rules), 'upgrade rules')
