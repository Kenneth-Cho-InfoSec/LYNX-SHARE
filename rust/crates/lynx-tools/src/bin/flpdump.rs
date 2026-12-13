// flpdump: shows the contents of an .flp project.
// Usage: flpdump [--events] file.flp
//
// Port of tools/flpdump.cpp.

use std::collections::BTreeMap;
use std::io::Write;

use lynx_formats::flp::{self, ChannelType, EventReader, PlaylistItemKind};

fn type_name(t: ChannelType) -> &'static str {
    match t {
        ChannelType::Sampler => "sampler",
        ChannelType::Native => "native",
        ChannelType::Instrument => "instrument",
        ChannelType::Layer => "layer",
        ChannelType::AudioClip => "audio clip",
        ChannelType::AutomationClip => "automation",
        ChannelType::Unknown => "?",
    }
}

fn dump_events(bytes: &[u8]) -> Result<(), flp::Error> {
    let mut reader = EventReader::new(bytes)?;
    let mut stats: BTreeMap<u32, (i32, usize)> = BTreeMap::new(); // id -> (count, bytes)

    while let Some(e) = reader.next()? {
        let s = stats.entry(e.id).or_insert((0, 0));
        s.0 += 1;
        s.1 += e.data.len();
    }

    println!("{:<12} {:>8} {:>10}", "event", "count", "bytes");
    for (id, s) in stats {
        println!("0x{:<10X} {:>8} {:>10}", id, s.0, s.1);
    }
    Ok(())
}

fn dump_project(bytes: &[u8]) -> Result<(), flp::Error> {
    let p = flp::parse_project(bytes, false)?;

    println!("Version    : {}", p.version);
    println!("PPQ        : {}", p.header.ppq);
    println!("Tempo      : {:.3} BPM", p.tempo);

    if !p.title.is_empty() {
        println!("Title      : {}", p.title);
    }
    if !p.artist.is_empty() {
        println!("Artist     : {}", p.artist);
    }
    if !p.genre.is_empty() {
        println!("Genre      : {}", p.genre);
    }

    println!("\nChannels ({})", p.channels.len());
    for c in &p.channels {
        let sample = if c.sample_path.is_empty() {
            String::new()
        } else {
            format!("  sample={}", c.sample_path)
        };
        println!(
            "  {:3}  {:<11}  {:<24}  plugin={:<16}  mixer={}{}",
            c.index,
            type_name(c.channel_type),
            c.name,
            c.plugin_name,
            c.mixer_track,
            sample
        );
    }

    println!("\nPatterns ({})", p.patterns.len());
    for pat in &p.patterns {
        let mut end = 0u32;
        for n in &pat.notes {
            end = end.max(n.position + n.length);
        }
        println!(
            "  {:3}  {:<24}  {:5} notes  up to tick {}",
            pat.index,
            pat.name,
            pat.notes.len(),
            end
        );
    }

    for a in &p.arrangements {
        println!(
            "\nArrangement {} \"{}\": {} playlist items",
            a.index,
            a.name,
            a.items.len()
        );

        let mut shown = 0;
        for item in &a.items {
            if shown == 15 {
                println!("  ...");
                break;
            }
            shown += 1;

            let is_pattern = item.kind == PlaylistItemKind::Pattern;
            let what = if is_pattern {
                let pat = p.find_pattern(item.index);
                let suffix = match pat {
                    Some(pat) if !pat.name.is_empty() => format!(" ({})", pat.name),
                    _ => String::new(),
                };
                format!("pattern {}{}", item.index, suffix)
            } else {
                let ch = p.find_channel(item.index);
                let suffix = match ch {
                    Some(ch) => format!(" ({})", ch.name),
                    None => String::new(),
                };
                format!("clip of channel {}{}", item.index, suffix)
            };

            println!(
                "  track {:3}  tick {:7}  dur {:6}  {}",
                item.track, item.position, item.length, what
            );
        }
    }

    println!("\nMixer: {} inserts", p.mixer.len());
    for m in &p.mixer {
        if !m.name.is_empty() {
            println!("  {:3}  {}", m.index, m.name);
        }
    }

    for w in &p.warnings {
        println!("WARNING: {}", w);
    }
    Ok(())
}

fn main() {
    let mut events = false;
    let mut path: Option<String> = None;

    for arg in std::env::args().skip(1) {
        if arg == "--events" {
            events = true;
        } else {
            path = Some(arg);
        }
    }

    let Some(path) = path else {
        let _ = writeln!(std::io::stderr(), "usage: flpdump [--events] file.flp");
        std::process::exit(2);
    };

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            let _ = writeln!(std::io::stderr(), "could not open {}", path);
            std::process::exit(1);
        }
    };

    let result = if events {
        dump_events(&bytes)
    } else {
        dump_project(&bytes)
    };

    if let Err(e) = result {
        let _ = writeln!(std::io::stderr(), "error: {}", e);
        std::process::exit(1);
    }
}
