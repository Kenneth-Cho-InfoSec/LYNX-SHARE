//! FL's Patcher: the plugin graph stored in the state. Port of `src/core/FlPatcher.cpp`.
//! LYNX handles the simple cases: a serial chain of effects and the main generator of a Patcher used
//! as an instrument.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatcherNode {
    pub plugin: String,
    pub state: Vec<u8>,
    pub generator: bool,
    pub id: u64,
    pub flags: u32,
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub placed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatcherPort {
    pub node: i32,  // −1 = a Patcher I/O pin
    pub input: bool,
    pub index: i32,
    pub kind: i32, // 0 audio, 1 MIDI, 2 control
    pub name: String,
    pub flags: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatcherCable {
    pub destination: u64,
    pub source: u64,
    pub gain: f32,
    pub kind: i32,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PatcherExprKind {
    #[default]
    Identity,
    Node,
    Series,
    Parallel,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatcherExpr {
    pub kind: PatcherExprKind,
    pub node: i32,
    pub bus: i32,
    pub gain: f32,
    pub children: Vec<PatcherExpr>,
}

impl PatcherExpr {
    fn identity(gain: f32) -> Self {
        Self { kind: PatcherExprKind::Identity, node: -1, bus: -1, gain, children: Vec::new() }
    }
    fn node(node: i32, bus: i32) -> Self {
        Self { kind: PatcherExprKind::Node, node, bus, gain: 1.0, children: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatcherBranch {
    pub nodes: Vec<i32>,
    pub gain: f32,
    pub band: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatcherGraph {
    pub nodes: Vec<PatcherNode>,
    pub serial_chain: Vec<i32>,
    pub branches: Vec<PatcherBranch>,
    pub pre_chain: Vec<i32>,
    pub splitter: i32,
    pub main_generator: i32,
    pub audio: Option<PatcherExpr>,
    pub ports: Vec<(u64, PatcherPort)>,
    pub cables: Vec<PatcherCable>,
    pub exposed: Vec<(u64, i32)>,
    pub input_x: f32,
    pub input_y: f32,
    pub output_x: f32,
    pub output_y: f32,
    pub io_placed: bool,
}

fn at_u32(p: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(p[offset..offset + 4].try_into().unwrap())
}
fn at_i32(p: &[u8], offset: usize) -> i32 {
    at_u32(p, offset) as i32
}
fn at_u64(p: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(p[offset..offset + 8].try_into().unwrap())
}
fn at_f32(p: &[u8], offset: usize) -> f32 {
    f32::from_bits(at_u32(p, offset))
}

// chunks "u32 id + u64 size + data"; id 0 = group (the content is more chunks)
fn for_each_chunk<'a>(p: &'a [u8], mut f: impl FnMut(u32, &'a [u8])) -> bool {
    let mut pos = 0;
    while pos + 12 <= p.len() {
        let id = at_u32(p, pos);
        let length = at_u64(p, pos + 4) as usize;
        if length > p.len() - pos - 12 {
            return false;
        }
        f(id, &p[pos + 12..pos + 12 + length]);
        pos += 12 + length;
    }
    pos == p.len()
}

fn text(p: &[u8], wide: bool) -> String {
    let mut out = String::new();
    if wide {
        // UTF-16LE → UTF-8
        let mut i = 0;
        while i + 1 < p.len() {
            let mut c = p[i] as u32 | ((p[i + 1] as u32) << 8);
            if (0xD800..0xDC00).contains(&c) && i + 3 < p.len() {
                let low = p[i + 2] as u32 | ((p[i + 3] as u32) << 8);
                if (0xDC00..0xE000).contains(&low) {
                    c = 0x10000 + ((c - 0xD800) << 10) + (low - 0xDC00);
                    i += 2;
                }
            }
            if let Some(ch) = char::from_u32(c) {
                out.push(ch);
            }
            i += 2;
        }
    } else {
        // 8-bit (version 3): Windows-1252 / Latin-1 → UTF-8
        for &b in p {
            out.push(char::from_u32(b as u32).unwrap_or('\u{FFFD}'));
        }
    }
    while out.ends_with('\0') {
        out.pop();
    }
    out
}

#[derive(Clone, Copy, Debug)]
struct Port {
    node: i32,
    input: bool,
    bus: i32,
    kind: i32,
}

#[derive(Clone, Copy, Debug)]
struct Connection {
    destination: u64,
    source: u64,
    gain: f32,
    kind: i32,
    disabled: bool,
}

fn is_splitter_name(name: &str) -> bool {
    let name = name.to_lowercase();
    name == "frequency splitter" || name == "fruity stereo shaper"
}

#[derive(Clone, Debug)]
struct SpEdge {
    from: i32,
    to: i32,
    expr: PatcherExpr,
}

fn flatten_series(mut a: PatcherExpr, mut b: PatcherExpr) -> PatcherExpr {
    let mut s = PatcherExpr {
        kind: PatcherExprKind::Series,
        node: -1,
        bus: -1,
        gain: a.gain * b.gain,
        children: Vec::new(),
    };
    for e in [&mut a, &mut b] {
        if e.kind == PatcherExprKind::Identity {
            continue;
        }
        if e.kind == PatcherExprKind::Series {
            s.children.append(&mut e.children);
        } else {
            e.gain = 1.0;
            s.children.push(std::mem::take(e));
        }
    }
    if s.children.is_empty() {
        return PatcherExpr::identity(s.gain);
    }
    if s.children.len() == 1 {
        let mut only = s.children.pop().unwrap();
        only.gain = s.gain;
        return only;
    }
    s
}

fn push_expr(p: &mut PatcherExpr, e: &mut PatcherExpr) {
    if e.kind == PatcherExprKind::Parallel && e.gain == 1.0 {
        p.children.append(&mut e.children);
    } else {
        p.children.push(std::mem::take(e));
    }
}

fn reduce(mut edges: Vec<SpEdge>, source: i32, sink: i32) -> Option<PatcherExpr> {
    for _ in 0..100_000 {
        if edges.len() == 1 && edges[0].from == source && edges[0].to == sink {
            return Some(edges[0].expr.clone());
        }
        let mut changed = false;

        // parallel
        'parallel: for i in 0..edges.len() {
            for j in i + 1..edges.len() {
                if edges[i].from == edges[j].from && edges[i].to == edges[j].to {
                    let mut p = PatcherExpr {
                        kind: PatcherExprKind::Parallel,
                        node: -1,
                        bus: -1,
                        gain: 1.0,
                        children: Vec::new(),
                    };
                    push_expr(&mut p, &mut edges[i].expr);
                    push_expr(&mut p, &mut edges[j].expr);
                    edges[i].expr = p;
                    edges.remove(j);
                    changed = true;
                    break 'parallel;
                }
            }
        }
        if changed {
            continue;
        }

        // series
        let mut in_count: BTreeMap<i32, i32> = BTreeMap::new();
        let mut out_count: BTreeMap<i32, i32> = BTreeMap::new();
        for e in &edges {
            *out_count.entry(e.from).or_insert(0) += 1;
            *in_count.entry(e.to).or_insert(0) += 1;
        }
        let candidates: Vec<(i32, i32)> = in_count.iter().map(|(&v, &n)| (v, n)).collect();
        for (v, n) in candidates {
            if v == source || v == sink || n != 1 || out_count.get(&v).copied().unwrap_or(0) != 1 {
                continue;
            }
            let a = edges.iter().position(|e| e.to == v).unwrap();
            let b = edges.iter().position(|e| e.from == v).unwrap();
            let expr = flatten_series(edges[a].expr.clone(), edges[b].expr.clone());
            let merged = SpEdge { from: edges[a].from, to: edges[b].to, expr };
            let hi = a.max(b);
            let lo = a.min(b);
            edges.remove(hi);
            edges.remove(lo);
            edges.push(merged);
            changed = true;
            break;
        }
        if !changed {
            return None;
        }
    }
    None
}

pub fn parse_patcher(state: &[u8]) -> Option<PatcherGraph> {
    if state.len() < 16 {
        return None;
    }
    let version = at_u32(state, 0);
    if !(3..=4).contains(&version) {
        return None;
    }
    let wide = version >= 4;

    let mut graph = PatcherGraph { splitter: -1, main_generator: -1, ..Default::default() };
    let mut ports: BTreeMap<u64, Port> = BTreeMap::new();
    let mut connections: Vec<Connection> = Vec::new();
    let mut input_pin = 0u64;
    let mut output_pin = 0u64;
    let mut has_input = false;
    let mut has_output = false;
    let mut positions: Vec<(u64, (f32, f32))> = Vec::new();

    let ok = for_each_chunk(&state[4..], |id, d| {
        if id == 1100 && d.len() >= 12 {
            graph.exposed.push((at_u64(d, 0), at_i32(d, 8)));
        }
        if id == 1600 && d.len() >= 16 {
            positions.push((at_u64(d, 0), (at_f32(d, 8), at_f32(d, 12))));
        }
        if id != 0 {
            return;
        }
        let mut sub: Vec<(u32, &[u8])> = Vec::new();
        for_each_chunk(d, |k, x| sub.push((k, x)));
        let Some(&(first, first_x)) = sub.first() else { return };

        if first == 5000 && first_x.len() >= 4 {
            let mut node = PatcherNode { generator: at_u32(first_x, 0) == 3, ..Default::default() };
            if first_x.len() >= 16 {
                node.id = at_u64(first_x, 4);
                node.flags = at_u32(first_x, 12);
            }
            let index = graph.nodes.len() as i32;
            for &(k, x) in &sub {
                match k {
                    5008 => node.plugin = text(x, wide),
                    5010 => node.label = text(x, wide),
                    5005 => node.state = x.to_vec(),
                    5009 if x.len() >= 20 => {
                        let port_id = at_u64(x, 8);
                        let input = (at_u32(x, 16) & 1) != 0;
                        let bus = at_i32(x, 4);
                        let kind = at_i32(x, 0);
                        ports.insert(port_id, Port { node: index, input, bus, kind });
                        graph.ports.push((
                            port_id,
                            PatcherPort { node: index, input, index: bus, kind, name: String::new(), flags: at_u32(x, 16) },
                        ));
                    }
                    _ => {}
                }
            }
            graph.nodes.push(node);
        } else if first == 1400 && first_x.len() >= 21 {
            let x = first_x;
            let port_id = at_u64(x, 0);
            let kind = at_i32(x, 8);
            let from_outside = (at_u32(x, 12) & 1) != 0;
            let bus = at_i32(x, 17);
            ports.insert(port_id, Port { node: -1, input: !from_outside, bus, kind });
            let mut name = String::new();
            for &(k, x2) in &sub {
                if k == 1402 {
                    name = text(x2, wide);
                }
            }
            graph.ports.push((port_id, PatcherPort { node: -1, input: !from_outside, index: bus, kind, name, flags: 0 }));
            if kind == 0 && bus == 0 && from_outside {
                input_pin = port_id;
                has_input = true;
            }
            if kind == 0 && bus == 0 && !from_outside {
                output_pin = port_id;
                has_output = true;
            }
        } else if first == 1300 && first_x.len() >= 25 {
            let x = first_x;
            let flags = at_u32(x, 20);
            connections.push(Connection {
                destination: at_u64(x, 0),
                source: at_u64(x, 8),
                gain: at_f32(x, 16),
                kind: if (flags & 2) != 0 { x[24] as i32 } else { -1 },
                disabled: (flags & 1) != 0,
            });
        } else if first == 1600 && first_x.len() >= 16 {
            positions.push((at_u64(first_x, 0), (at_f32(first_x, 8), at_f32(first_x, 12))));
        }
    });
    if !ok {
        return None;
    }

    // positions: the nodes by id; the first two others are the I/O nodes (input, then output)
    {
        let mut io = 0;
        for &(node_id, (x, y)) in &positions {
            if node_id != 0 {
                if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == node_id) {
                    node.x = x;
                    node.y = y;
                    node.placed = true;
                    continue;
                }
            }
            if io == 0 {
                graph.input_x = x;
                graph.input_y = y;
                io += 1;
            } else if io == 1 {
                graph.output_x = x;
                graph.output_y = y;
                graph.io_placed = true;
                io += 1;
            }
        }
    }

    // every cable, resolved (class from byte 24 if valid, else the destination port's)
    for c in &connections {
        let mut kind = c.kind;
        if kind < 0 {
            kind = ports.get(&c.destination).map(|p| p.kind).unwrap_or(2);
        }
        graph.cables.push(PatcherCable {
            destination: c.destination,
            source: c.source,
            gain: c.gain,
            kind,
            disabled: c.disabled,
        });
    }

    // Disabled cables are dropped.
    connections.retain(|c| !c.disabled);
    for c in &mut connections {
        if c.kind < 0 {
            c.kind = ports.get(&c.destination).map(|p| p.kind).unwrap_or(2);
        }
    }

    // main generator: the one reaching the output with the most gain
    let mut best = -1.0f32;
    for c in &connections {
        if c.kind == 0 && has_output && c.destination == output_pin {
            if let Some(src) = ports.get(&c.source) {
                if src.node >= 0 && graph.nodes[src.node as usize].generator && c.gain > best {
                    best = c.gain;
                    graph.main_generator = src.node;
                }
            }
        }
    }

    // serial chain: only audio edges on bus 0, each node with one input and one output
    if has_input && has_output {
        let mut next: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        let mut audio_edges = 0;
        let mut simple = true;
        for c in &connections {
            if c.kind != 0 {
                continue;
            }
            let (Some(src), Some(dst)) = (ports.get(&c.source), ports.get(&c.destination)) else { continue };
            audio_edges += 1;
            if src.bus != 0 || dst.bus != 0 || (c.gain - 1.0).abs() > 1e-3 {
                simple = false;
            }
            let from = if src.node >= 0 {
                src.node
            } else if c.source == input_pin {
                -1
            } else {
                -3
            };
            let to = if dst.node >= 0 {
                dst.node
            } else if c.destination == output_pin {
                -2
            } else {
                -3
            };
            if from == -3 || to == -3 {
                simple = false;
            }
            next.entry(from).or_default().push(to);
        }

        let mut chain = Vec::new();
        let mut cursor = -1;
        while simple && next.get(&cursor).map_or(0, |v| v.len()) == 1 {
            cursor = next[&cursor][0];
            if cursor == -2 {
                break;
            }
            if cursor < 0 || graph.nodes[cursor as usize].generator || chain.len() > graph.nodes.len() {
                simple = false;
                break;
            }
            chain.push(cursor);
        }
        if simple && cursor == -2 && audio_edges == chain.len() as i32 + 1 {
            graph.serial_chain = chain;
        }
    }

    // parallel branches
    if has_input && has_output {
        #[derive(Clone, Copy)]
        struct Edge {
            from: i32,
            to: i32,
            from_bus: i32,
            gain: f32,
        }
        let mut edges: Vec<Edge> = Vec::new();
        let mut ok = true;
        for c in &connections {
            if c.kind != 0 {
                continue;
            }
            let (Some(src), Some(dst)) = (ports.get(&c.source), ports.get(&c.destination)) else { continue };
            if dst.bus != 0 {
                continue;
            }
            let from = if src.node >= 0 {
                src.node
            } else if c.source == input_pin {
                -1
            } else {
                -3
            };
            let to = if dst.node >= 0 {
                dst.node
            } else if c.destination == output_pin {
                -2
            } else {
                -3
            };
            if from == -3 || to == -3 {
                ok = false;
                continue;
            }
            edges.push(Edge { from, to, from_bus: src.bus, gain: if c.gain.is_finite() { c.gain } else { 1.0 } });
        }

        let is_splitter = |n: i32| is_splitter_name(&graph.nodes[n as usize].plugin);
        let outs = |n: i32| -> Vec<usize> { edges.iter().enumerate().filter(|(_, e)| e.from == n).map(|(i, _)| i).collect() };
        let count_to = |n: i32| edges.iter().filter(|e| e.to == n).count() as i32;

        // only bus 0 outside the splitter
        for e in &edges {
            if e.from_bus != 0 && (e.from < 0 || !is_splitter(e.from)) {
                ok = false;
            }
        }

        let mut consumed = vec![false; edges.len()];
        let mut cursor = -1;
        let mut pre_gain = 1.0f32;
        let mut pre: Vec<i32> = Vec::new();
        while ok {
            let o = outs(cursor);
            if o.len() != 1 || edges[o[0]].to < 0 || count_to(edges[o[0]].to) != 1 {
                break;
            }
            consumed[o[0]] = true;
            pre_gain *= edges[o[0]].gain;
            cursor = edges[o[0]].to;
            if graph.nodes[cursor as usize].generator {
                ok = false;
            }
            pre.push(cursor);
            if is_splitter(cursor) {
                break;
            }
        }

        let mut branches: Vec<PatcherBranch> = Vec::new();
        let splitter_here = cursor >= 0 && is_splitter(cursor);
        for i in outs(cursor) {
            if !ok {
                break;
            }
            consumed[i] = true;
            let mut branch = PatcherBranch { nodes: Vec::new(), gain: pre_gain * edges[i].gain, band: if splitter_here { edges[i].from_bus } else { 0 } };
            let mut at = edges[i].to;
            while ok && at >= 0 {
                let o = outs(at);
                if graph.nodes[at as usize].generator
                    || is_splitter(at)
                    || count_to(at) != 1
                    || o.len() != 1
                    || branch.nodes.len() > graph.nodes.len()
                {
                    ok = false;
                    break;
                }
                branch.nodes.push(at);
                consumed[o[0]] = true;
                branch.gain *= edges[o[0]].gain;
                at = edges[o[0]].to;
            }
            if at != -2 {
                ok = false;
            }
            branches.push(branch);
        }

        if ok && consumed.iter().all(|&c| c) && (branches.len() >= 2 || (splitter_here && !branches.is_empty())) {
            if splitter_here {
                graph.splitter = cursor;
                pre.pop();
            }
            graph.pre_chain = pre;
            graph.branches = branches;
        }
    }

    // audio graph reduced to series/parallel
    if has_input && has_output {
        #[derive(Clone, Copy)]
        struct Edge {
            from: i32,
            to: i32,
            from_bus: i32,
            gain: f32,
        }
        let mut edges: Vec<Edge> = Vec::new();
        let mut valid = true;
        for c in &connections {
            if c.kind != 0 {
                continue;
            }
            let (Some(src), Some(dst)) = (ports.get(&c.source), ports.get(&c.destination)) else { continue };
            if dst.bus != 0 {
                continue;
            }
            let from = if src.node >= 0 {
                src.node
            } else if c.source == input_pin {
                -1
            } else {
                -3
            };
            let to = if dst.node >= 0 {
                dst.node
            } else if c.destination == output_pin {
                -2
            } else {
                -3
            };
            if from == -3 || to == -3 {
                continue;
            }
            edges.push(Edge { from, to, from_bus: src.bus, gain: if c.gain.is_finite() { c.gain } else { 1.0 } });
        }

        // prune: only nodes reachable from IN that also reach OUT
        let reach = |start: i32, forward: bool| -> BTreeSet<i32> {
            let mut seen = BTreeSet::from([start]);
            let mut stack = vec![start];
            while let Some(v) = stack.pop() {
                for e in &edges {
                    if (if forward { e.from } else { e.to }) == v {
                        let n = if forward { e.to } else { e.from };
                        if seen.insert(n) {
                            stack.push(n);
                        }
                    }
                }
            }
            seen
        };
        let from_in = reach(-1, true);
        let to_out = reach(-2, false);
        edges.retain(|e| from_in.contains(&e.from) && to_out.contains(&e.from) && from_in.contains(&e.to) && to_out.contains(&e.to));

        // splitters with outputs on bus ≠ 0 become one vertex per used bus
        let mut split_buses: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::new();
        for e in &edges {
            if e.from >= 0 && e.from_bus != 0 {
                if !is_splitter_name(&graph.nodes[e.from as usize].plugin) {
                    valid = false;
                }
                split_buses.entry(e.from).or_default().insert(e.from_bus);
            }
        }
        for e in &edges {
            if e.from >= 0 && split_buses.contains_key(&e.from) {
                split_buses.get_mut(&e.from).unwrap().insert(e.from_bus);
            }
        }

        let mut vin: BTreeMap<(i32, i32), i32> = BTreeMap::new();
        let mut vout: BTreeMap<(i32, i32), i32> = BTreeMap::new();
        let mut next = 2;
        let mut sp: Vec<SpEdge> = Vec::new();
        fn vertex_pair(
            n: i32,
            bus: i32,
            vin: &mut BTreeMap<(i32, i32), i32>,
            vout: &mut BTreeMap<(i32, i32), i32>,
            next: &mut i32,
            sp: &mut Vec<SpEdge>,
        ) {
            let key = (n, bus);
            if !vin.contains_key(&key) {
                vin.insert(key, *next);
                *next += 1;
                vout.insert(key, *next);
                *next += 1;
                sp.push(SpEdge { from: vin[&key], to: vout[&key], expr: PatcherExpr::node(n, bus) });
            }
        }
        let buses_of = |n: i32| -> Vec<i32> {
            match split_buses.get(&n) {
                Some(set) => set.iter().copied().collect(),
                None => vec![-1],
            }
        };
        for e in &edges {
            if (e.from >= 0 && graph.nodes[e.from as usize].generator) || (e.to >= 0 && graph.nodes[e.to as usize].generator) {
                valid = false;
            }
            let from_bus = if e.from >= 0 && split_buses.contains_key(&e.from) { e.from_bus } else { -1 };
            let mut from = 0;
            if e.from >= 0 {
                vertex_pair(e.from, from_bus, &mut vin, &mut vout, &mut next, &mut sp);
                from = vout[&(e.from, from_bus)];
            }
            // the cable entering a splitter feeds all of its buses
            let buses = if e.to >= 0 { buses_of(e.to) } else { vec![-1] };
            for bus in buses {
                let mut to = 1;
                if e.to >= 0 {
                    vertex_pair(e.to, bus, &mut vin, &mut vout, &mut next, &mut sp);
                    to = vin[&(e.to, bus)];
                }
                sp.push(SpEdge { from, to, expr: PatcherExpr::identity(e.gain) });
            }
        }
        if valid && !sp.is_empty() {
            graph.audio = reduce(sp, 0, 1);
        }
    }

    Some(graph)
}

// C atoi: leading spaces, an optional sign and the digits that follow.
fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        i += 1;
    }
    (sign * v).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

pub fn fl_patcher_midi_pin_port(pin: &PatcherPort) -> i32 {
    if pin.kind != 1 {
        return -2;
    }
    if pin.name == "Notes" {
        return -1;
    }
    for prefix in ["MIDI port ", "MIDI Port "] {
        if let Some(rest) = pin.name.strip_prefix(prefix) {
            let n = atoi(rest);
            return if (0..256).contains(&n) { n } else { -2 };
        }
    }
    if (0..256).contains(&pin.index) {
        pin.index
    } else {
        -2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: u32, data: &[u8]) -> Vec<u8> {
        let mut v = id.to_le_bytes().to_vec();
        v.extend_from_slice(&(data.len() as u64).to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    fn wide_text(s: &str) -> Vec<u8> {
        let mut v = Vec::new();
        for c in s.encode_utf16() {
            v.extend_from_slice(&c.to_le_bytes());
        }
        v
    }

    fn node(name: &str, id: u64, generator: bool) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend_from_slice(&(if generator { 3u32 } else { 0 }).to_le_bytes());
        header.extend_from_slice(&id.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        let mut body = chunk(5000, &header);
        body.extend_from_slice(&chunk(5008, &wide_text(name)));
        for (port, input) in [(id * 10 + 1, true), (id * 10 + 2, false)] {
            let mut port_header = Vec::new();
            port_header.extend_from_slice(&0u32.to_le_bytes()); // audio
            port_header.extend_from_slice(&0u32.to_le_bytes()); // bus
            port_header.extend_from_slice(&port.to_le_bytes());
            port_header.extend_from_slice(&(if input { 1u32 } else { 0 }).to_le_bytes());
            body.extend_from_slice(&chunk(5009, &port_header));
        }
        chunk(0, &body)
    }

    fn pin(id: u64, kind: u32, from_outside: bool, bus: i32, name: &str) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend_from_slice(&id.to_le_bytes());
        header.extend_from_slice(&kind.to_le_bytes());
        header.extend_from_slice(&(if from_outside { 1u32 } else { 0 }).to_le_bytes());
        header.push(0);
        header.extend_from_slice(&bus.to_le_bytes());
        let mut body = chunk(1400, &header);
        body.extend_from_slice(&chunk(1402, &wide_text(name)));
        chunk(0, &body)
    }

    fn cable(dst: u64, src: u64, gain: f32, flags: u32) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend_from_slice(&dst.to_le_bytes());
        header.extend_from_slice(&src.to_le_bytes());
        header.extend_from_slice(&gain.to_le_bytes());
        header.extend_from_slice(&flags.to_le_bytes());
        header.push(0);
        chunk(0, &chunk(1300, &header))
    }

    fn state(chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut v = 4u32.to_le_bytes().to_vec();
        for c in chunks {
            v.extend_from_slice(c);
        }
        v
    }

    #[test]
    fn serial_chain_of_two_effects() {
        let s = state(&[
            pin(1, 0, true, 0, "Audio input"),
            pin(2, 0, false, 0, "Audio output"),
            node("Fruity Delay 3", 10, false),
            node("Fruity Reeverb 2", 11, false),
            cable(10 * 10 + 1, 1, 1.0, 0),
            cable(11 * 10 + 1, 10 * 10 + 2, 1.0, 0),
            cable(2, 11 * 10 + 2, 1.0, 0),
        ]);
        let g = parse_patcher(&s).unwrap();
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.serial_chain, vec![0, 1]);
        assert!(g.branches.is_empty());
    }

    #[test]
    fn parallel_branches_from_input() {
        let s = state(&[
            pin(1, 0, true, 0, "Audio input"),
            pin(2, 0, false, 0, "Audio output"),
            node("A", 10, false),
            node("B", 11, false),
            cable(10 * 10 + 1, 1, 1.0, 0),
            cable(11 * 10 + 1, 1, 1.0, 0),
            cable(2, 10 * 10 + 2, 1.0, 0),
            cable(2, 11 * 10 + 2, 1.0, 0),
        ]);
        let g = parse_patcher(&s).unwrap();
        assert_eq!(g.branches.len(), 2);
        assert!(g.branches.iter().all(|b| b.nodes.len() == 1));
    }

    #[test]
    fn main_generator_is_the_loudest_to_output() {
        let s = state(&[
            pin(1, 0, true, 0, "Audio input"),
            pin(2, 0, false, 0, "Audio output"),
            node("Gen A", 10, true),
            node("Gen B", 11, true),
            cable(2, 10 * 10 + 2, 0.5, 0),
            cable(2, 11 * 10 + 2, 0.9, 0),
        ]);
        let g = parse_patcher(&s).unwrap();
        assert_eq!(g.main_generator, 1);
    }

    #[test]
    fn disabled_cable_is_kept_in_cables_but_not_used() {
        let s = state(&[
            pin(1, 0, true, 0, "Audio input"),
            pin(2, 0, false, 0, "Audio output"),
            node("A", 10, false),
            cable(10 * 10 + 1, 1, 1.0, 1),
            cable(2, 1, 1.0, 0),
        ]);
        let g = parse_patcher(&s).unwrap();
        assert_eq!(g.cables.len(), 2);
        assert!(g.cables[0].disabled);
        assert!(g.serial_chain.is_empty());
    }

    #[test]
    fn rejects_wrong_version_and_truncated() {
        assert!(parse_patcher(&[]).is_none());
        let mut s = state(&[]);
        s[0] = 2;
        assert!(parse_patcher(&s).is_none());
        // a chunk longer than the buffer
        let mut bad = 4u32.to_le_bytes().to_vec();
        bad.extend_from_slice(&1u32.to_le_bytes());
        bad.extend_from_slice(&100u64.to_le_bytes());
        assert!(parse_patcher(&bad).is_none());
    }

    #[test]
    fn midi_pin_ports() {
        let mut p = PatcherPort { kind: 1, name: "Notes".into(), ..Default::default() };
        assert_eq!(fl_patcher_midi_pin_port(&p), -1);
        p.name = "MIDI port 3".into();
        assert_eq!(fl_patcher_midi_pin_port(&p), 3);
        p.name = "Other".into();
        p.index = 5;
        assert_eq!(fl_patcher_midi_pin_port(&p), 5);
        p.kind = 0;
        assert_eq!(fl_patcher_midi_pin_port(&p), -2);
    }

    #[test]
    fn atoi_matches_c() {
        assert_eq!(atoi("  -12abc"), -12);
        assert_eq!(atoi("+7"), 7);
        assert_eq!(atoi("x"), 0);
    }

    // Derived from FlPatcher.cpp: an empty project is an empty graph, a cable to a missing pin is
    // ignored by the audio reduction, and only the two splitter names split.
    #[test]
    fn empty_and_incomplete_graphs() {
        let g = parse_patcher(&state(&[chunk(9999, &[0u8; 8])])).unwrap(); // no nodes, one ignored chunk
        assert!(g.nodes.is_empty() && g.serial_chain.is_empty() && g.branches.is_empty());
        assert_eq!(g.main_generator, -1);

        let s = state(&[
            pin(1, 0, true, 0, "Audio input"),
            pin(2, 0, false, 0, "Audio output"),
            node("A", 10, false),
            cable(999, 1, 1.0, 0), // no such destination port
            cable(10 * 10 + 1, 1, 1.0, 0),
            cable(2, 10 * 10 + 2, 1.0, 0),
        ]);
        let g = parse_patcher(&s).unwrap();
        assert_eq!(g.cables.len(), 3);
        assert_eq!(g.serial_chain, vec![0]);

        assert!(is_splitter_name("Frequency Splitter"));
        assert!(is_splitter_name("fruity stereo shaper")); // case-insensitive
        assert!(!is_splitter_name("Fruity Delay 3"));
    }
}
