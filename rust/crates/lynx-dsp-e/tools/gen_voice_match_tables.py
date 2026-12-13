#!/usr/bin/env python3
"""Convert the C++ VoiceMatch table includes into Rust static arrays.

usage: gen_voice_match_tables.py <out.rs> <in.inc> [...]
"""
import re, sys

DECL = re.compile(r'(?:static\s+)?constexpr\s+(float|double)\s+(\w+)\s*((?:\[\s*\d+\s*\])+)\s*(?:=\s*)?\{')
SCALAR = re.compile(r'(?:static\s+)?constexpr\s+(float|double)\s+((?:\w+\s*=\s*[-+0-9.eEf]+\s*,?\s*)+);')
NUM = re.compile(r'-?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][-+]?\d+)?f?')

def rust_num(tok, ty):
    tok = tok.rstrip('f')
    if 'e' not in tok and 'E' not in tok and '.' not in tok:
        tok += '.0'
    return tok

def rust_type(ty, dims):
    t = 'f32' if ty == 'float' else 'f64'
    for _ in dims:
        t = '[%s; %d]' % (t, 0)
    # rebuild from inside out with real sizes
    t = 'f32' if ty == 'float' else 'f64'
    for d in reversed(dims):
        t = '[%s; %d]' % (t, d)
    return t

def emit(vals, dims, state, ty):
    if not dims:
        v = vals[state[0]]
        state[0] += 1
        return rust_num(v, ty)
    return '[' + ', '.join(emit(vals, dims[1:], state, ty) for _ in range(dims[0])) + ']'

def parse(path):
    s = open(path).read()
    # strip comments
    s = re.sub(r'//[^\n]*', '', s)
    out = []
    pos = 0
    while True:
        m = SCALAR.search(s, pos)
        d = DECL.search(s, pos)
        if m and (not d or m.start() < d.start()):
            ty = m.group(1)
            for name, val in re.findall(r'(\w+)\s*=\s*([-+0-9.eEf]+)', m.group(2)):
                out.append((name, ty, [], [val]))
            pos = m.end()
            continue
        m = DECL.search(s, pos)
        if not m:
            break
        ty, name, dimtxt = m.group(1), m.group(2), m.group(3)
        dims = [int(x) for x in re.findall(r'\d+', dimtxt)]
        i = m.end()
        depth = 1
        while depth:
            if s[i] == '{': depth += 1
            elif s[i] == '}': depth -= 1
            i += 1
        body = s[m.end():i-1]
        vals = NUM.findall(body)
        expect = 1
        for d in dims: expect *= d
        if len(vals) != expect:
            sys.exit('%s: %s expected %d values, got %d' % (path, name, expect, len(vals)))
        out.append((name, ty, dims, vals))
        pos = i
    return out

def main():
    dst = sys.argv[1]
    decls = []
    for src in sys.argv[2:]:
        decls.extend(parse(src))
    with open(dst, 'w') as f:
        f.write('// Generated from the C++ VoiceMatch table includes by tools/gen_voice_match_tables.py.\n')
        f.write('#![allow(dead_code)]\n\n')
        for name, ty, dims, vals in decls:
            idx = [0]
            body = emit(vals, dims, idx, ty)
            f.write('pub static %s: %s = %s;\n\n' % (name.upper(), rust_type(ty, dims), body))

main()
