// recbench: LYNX's audio recording path without an audio device, on the real classes (TakeStream +
// WavTakeWriter), the way AudioEngine runs them: an "audio thread" paced at real time pushes every block of N
// takes into their streams, a "recording thread" drains them every 5 ms into crash-safe WAV files.
//
// Port of tools/recbench.cpp.
//
// usage: recbench --dir <folder> [--takes N] [--seconds S] [--rate R] [--block B] [--channels 1|2]
//                 [--format pcm24|float32|pcm16] [--sync S] [--stall MS] [--capacity FRAMES]

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use lynx_engine::take_recording::{SampleFormat, TakeStream, WavTakeWriter};
use lynx_tools_e::bench::{InstructionCounter, atof, atoi, thread_usage};

// --- main -----------------------------------------------------------------------------------------------------------

struct TakeStats {
    pulled: AtomicI64,
    max_held: AtomicI64,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dir = String::new();
    let mut takes = 8i32;
    let mut rate = 48000i32;
    let mut block = 128i32;
    let mut channels = 2i32;
    let mut capacity = 1i32 << 20;
    let mut seconds = 20.0f64;
    let mut sync_seconds = 1.0f64;
    let mut stall_ms = 0.0f64;
    let mut format = SampleFormat::Pcm24;

    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        let mut next = || {
            if i + 1 < args.len() {
                i += 1;
                args[i].clone()
            } else {
                "0".to_string()
            }
        };
        match a {
            "--dir" => dir = next(),
            "--takes" => takes = atoi(&next()).clamp(1, 64),
            "--seconds" => seconds = atof(&next()),
            "--rate" => rate = atoi(&next()),
            "--block" => block = 16.max(atoi(&next())),
            "--channels" => channels = atoi(&next()).clamp(1, 2),
            "--sync" => sync_seconds = atof(&next()),
            "--stall" => stall_ms = atof(&next()),
            "--capacity" => capacity = atoi(&next()),
            "--format" => {
                format = match next().as_str() {
                    "float32" => SampleFormat::Float32,
                    "pcm16" => SampleFormat::Pcm16,
                    _ => SampleFormat::Pcm24,
                }
            }
            _ => {}
        }
        i += 1;
    }

    if dir.is_empty() {
        eprintln!("usage: recbench --dir <folder> [--takes N] [--seconds S] [--rate R] [--block B] ...");
        std::process::exit(2);
    }
    let _ = std::fs::create_dir_all(&dir);

    let made0 = Instant::now();
    let mut streams: Vec<Arc<TakeStream>> = Vec::new();
    let mut stats: Vec<Arc<TakeStats>> = Vec::new();
    let mut writers: Vec<WavTakeWriter> = Vec::new();
    for k in 0..takes {
        let stream = Arc::new(TakeStream::new(channels, capacity as usize));
        let mut writer = WavTakeWriter::new();
        let path = format!("{dir}/take{k}.wav");
        if !writer.open(&path, rate as f64, channels, format, sync_seconds, 5.0, 0.0) {
            eprintln!("could not open {}", writer.error());
            std::process::exit(1);
        }
        streams.push(stream);
        stats.push(Arc::new(TakeStats { pulled: AtomicI64::new(0), max_held: AtomicI64::new(0) }));
        writers.push(writer);
    }
    let make_ms = made0.elapsed().as_secs_f64() * 1000.0;

    let done = Arc::new(AtomicBool::new(false));

    // recording thread
    let streams_r = streams.clone();
    let stats_r = stats.clone();
    let done_r = done.clone();
    let recorder = thread::spawn(move || {
        let mut scratch = vec![0.0f32; 2 * 8192];
        let mut busy_ms = 0.0f64;
        let mut longest_write = 0.0f64;
        let mut write_ms: Vec<f64> = Vec::new();
        let mut next_stall = Instant::now() + Duration::from_secs(1);
        loop {
            let finishing = done_r.load(Ordering::Relaxed);
            let t0 = Instant::now();
            for k in 0..streams_r.len() {
                loop {
                    let (a, b) = scratch.split_at_mut(8192);
                    let got = streams_r[k].pull(&mut [a, b], 8192);
                    if got == 0 {
                        break;
                    }
                    let out = [&a[..got], &b[..got]];
                    let w0 = Instant::now();
                    writers[k].write(&out, got);
                    let w = w0.elapsed().as_secs_f64() * 1000.0;
                    longest_write = longest_write.max(w);
                    if w > 1.0 {
                        write_ms.push(w);
                    }
                    stats_r[k].pulled.fetch_add(got as i64, Ordering::Relaxed);
                }
            }
            if stall_ms > 0.0 && Instant::now() >= next_stall {
                thread::sleep(Duration::from_secs_f64(stall_ms / 1000.0));
                next_stall += Duration::from_secs(1);
            }
            busy_ms += t0.elapsed().as_secs_f64() * 1000.0;
            if finishing {
                break;
            }
            thread::sleep(Duration::from_millis(5)); // (the Drainer's 5 ms time slice)
        }
        (busy_ms, longest_write, write_ms, writers)
    });

    // audio thread (this one): paced blocks
    let blocks = (seconds * rate as f64 / block as f64) as i32;
    let period = Duration::from_secs_f64(block as f64 / rate as f64);
    let counter = InstructionCounter::new();
    let mut instr: i64 = 0;
    let mut worst_instr: i64 = 0;
    let mut worst_push_us = 0.0f64;
    let u0 = thread_usage();
    let mut due = Instant::now();
    let mut seed = 1u32;
    let mut phase = 0.0f64;
    let mut input: Vec<Vec<f32>> = vec![vec![0.0; block as usize]; channels as usize];
    for _b in 0..blocks {
        let now = Instant::now();
        if due > now {
            thread::sleep(due - now);
        }
        due += period;
        for i in 0..block as usize {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            phase += 220.0 / rate as f64;
            let v = (0.3 * (std::f64::consts::TAU * phase).sin()) as f32
                + ((seed >> 9) as i32 - (1 << 22)) as f32 * 1e-9f32;
            for c in input.iter_mut() {
                c[i] = v;
            }
        }
        let data: Vec<&[f32]> = input.iter().map(|c| c.as_slice()).collect();
        let p0 = Instant::now();
        counter.start();
        for s in streams.iter() {
            s.push(&data, block as usize);
        }
        let n = counter.stop();
        worst_push_us = worst_push_us.max(p0.elapsed().as_secs_f64() * 1e6);
        instr += n;
        worst_instr = worst_instr.max(n);
        for (s, st) in streams.iter().zip(stats.iter()) {
            let held = s.pushed_frames() - st.pulled.load(Ordering::Relaxed);
            st.max_held.fetch_max(held, Ordering::Relaxed);
        }
    }
    let u1 = thread_usage();
    for s in streams.iter() {
        s.finish();
    }
    done.store(true, Ordering::Relaxed);
    let (busy_ms, longest_write, mut write_ms, mut writers) = recorder.join().unwrap();
    let mut lost = 0i64;
    let mut held = 0i64;
    let mut frames = 0i64;
    for (s, st) in streams.iter().zip(stats.iter()) {
        lost += s.lost_frames();
        held = held.max(st.max_held.load(Ordering::Relaxed));
    }
    for w in writers.iter_mut() {
        frames += w.frames();
        w.close();
    }
    write_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let audio_ms = 1000.0 * blocks as f64 * block as f64 / rate as f64;
    let p50 = if write_ms.is_empty() { 0.0 } else { write_ms[write_ms.len() / 2] };
    let p95 = if write_ms.is_empty() {
        0.0
    } else {
        write_ms[((0.95 * write_ms.len() as f64) as usize).min(write_ms.len() - 1)]
    };
    println!(
        "RESULT takes={} rate={} block={} ch={} sync={:.1}s stall={:.0}ms | make {:.1} ms | audio thread: {:.1} instr/block/take, worst block {} instr, worst push {:.1} us, minor faults {} major {} ctx vol {} invol {} | recorder: busy {:.2} % of real time, longest write {:.1} ms, writes > 1 ms: {} (p50 {:.1}, p95 {:.1}) | ring: most held {} frames ({:.1} % of {}) | lost {} frames | written {} of {}",
        takes,
        rate,
        block,
        channels,
        sync_seconds,
        stall_ms,
        make_ms,
        instr as f64 / blocks.max(1) as f64 / takes as f64,
        worst_instr,
        worst_push_us,
        u1.0 - u0.0,
        u1.1 - u0.1,
        u1.2 - u0.2,
        u1.3 - u0.3,
        100.0 * busy_ms / audio_ms,
        longest_write,
        write_ms.len(),
        p50,
        p95,
        held,
        100.0 * held as f64 / capacity as f64,
        capacity,
        lost,
        frames,
        blocks as i64 * block as i64 * takes as i64
    );
}
