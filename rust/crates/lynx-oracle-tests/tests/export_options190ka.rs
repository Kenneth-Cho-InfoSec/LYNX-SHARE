//! Translation of all five cases of `tests/Export190kaTests.inc` against the public
//! `lynx_engine_h::export_options` API (the port of `core/ExportOptions.{h,cpp}`;
//! `lynx-core-f`'s copy is the same API but that crate's `lynx-core-d` dependency
//! does not compile in this workspace).
//! Nothing skipped: formats/order, settings round trip + pre-D5 files, size estimate + FL mask,
//! AAC rates and decimation are all public.

use lynx_engine_h::export_options::*;

fn level_rms(x: &[f32], from: usize, to: usize) -> f64 {
    let mut sum = 0.0;
    for i in from..to {
        sum += (x[i] as f64) * (x[i] as f64);
    }
    (sum / ((to - from).max(1) as f64)).sqrt()
}

fn test_sine(hz: f64, rate: f64, n: usize, amplitude: f64) -> Vec<f32> {
    (0..n)
        .map(|i| (amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin()) as f32)
        .collect()
}

#[test]
fn export190ka_formats_names_extensions_and_order() {
    assert_eq!(FORMAT_COUNT, 6);
    assert_eq!(Format::Aiff as i32, 4);
    assert_eq!(Format::Aac as i32, 5); // appended: saved numbers keep their meaning
    assert_eq!(extension(Format::Aiff), ".aif");
    assert_eq!(extension(Format::Aac), ".m4a");
    assert_eq!(extension(Format::Wav), ".wav");
    assert_eq!(extension(Format::Flac), ".flac");
    assert_eq!(format_name(Format::Aiff), "AIFF");
    assert_eq!(format_name(Format::Aac), "M4A");
    assert_eq!(format_name(Format::Wav), "WAV");
    assert_eq!(format_name(Format::Ogg), "OGG");
    assert_eq!(aac_bitrates(), &[96, 128, 160, 192]);

    let mut o = Options::default();
    o.format = Format::Aac;
    o.more_formats = (1u32 << Format::Aiff as u32) | (1u32 << Format::Wav as u32) | (1u32 << Format::Flac as u32);
    let f = formats_of(&o);
    assert_eq!(f, vec![Format::Aac, Format::Wav, Format::Flac, Format::Aiff]);
    // the main format is never "more"; the six bits are kept, nothing above them
    let mut self_m = o.clone();
    self_m.more_formats |= 1u32 << Format::Aac as u32;
    assert_eq!(clamped(self_m.clone()).more_formats, o.more_formats);
    self_m.more_formats = 0xFF;
    assert_eq!(clamped(self_m).more_formats, 0x1F);

    // bits and dither: AIFF is integer 16/24 (dithered as WAV/FLAC), M4A encodes 16-bit with no dither
    let mut a = Options::default();
    a.format = Format::Aiff;
    a.aiff_bits = 16;
    assert_eq!(file_bits(&a), 16);
    assert!(uses_dither(&a));
    a.aiff_bits = 24;
    assert_eq!(file_bits(&a), 24);
    assert!(uses_dither(&a));
    a.dither = DitherMode::None;
    assert!(!uses_dither(&a));
    let mut m = Options::default();
    m.format = Format::Aac;
    assert_eq!(file_bits(&m), 16);
    assert!(!uses_dither(&m));
}

#[test]
fn export190ka_settings_round_trip_and_old_files() {
    let mut o = Options::default();
    o.format = Format::Aiff;
    o.aiff_bits = 16;
    o.aac_kbps = 128;
    o.more_formats = (1u32 << Format::Aac as u32) | (1u32 << Format::Mp3 as u32);
    assert_eq!(from_text(&to_text(&o)), o);
    o.format = Format::Aac;
    o.more_formats = 1u32 << Format::Aiff as u32;
    assert_eq!(from_text(&to_text(&o)), o);

    // a file saved before D5 (no aiffBits/aacKbps; every old "more" bit) loads exactly as before, with defaults
    let old = "format=3\nwavBits=16\nflacBits=16\nflacLevel=7\nmp3Kbps=192\noggKbps=160\nsampleRate=48000\nmoreFormats=7\n";
    let back = from_text(old);
    assert_eq!(back.format, Format::Flac);
    assert_eq!(back.wav_bits, 16);
    assert_eq!(back.flac_bits, 16);
    assert_eq!(back.flac_level, 7);
    assert_eq!(back.mp3_kbps, 192);
    assert_eq!(back.more_formats, 7);
    assert_eq!(back.aiff_bits, 24);
    assert_eq!(back.aac_kbps, 192);
    assert_eq!(from_text("format=1\nmoreFormats=15\n").more_formats, 13); // MP3 is the main one

    // bad values: nearest bitrate, AIFF has no 32-bit, unknown formats and bits fall back
    let bad = from_text("format=6\naiffBits=32\naacKbps=150\nmoreFormats=999\n");
    assert_eq!(bad.format, Format::Wav);
    assert_eq!(bad.aiff_bits, 24);
    assert_eq!(bad.aac_kbps, 160);
    assert_eq!(bad.more_formats, 0x3E);
    assert_eq!(from_text("aacKbps=20\n").aac_kbps, 96);
    assert_eq!(from_text("aacKbps=320\n").aac_kbps, 192);
    assert_eq!(from_text("format=5\n").format, Format::Aac);

    // presets and "same as last time" carry the new formats
    let p = Preset { name: "M4A demo".to_string(), options: o.clone() };
    assert_eq!(presets_from_text(&presets_to_text(&[p.clone()])), vec![p]);
    let last = LastExport { options: o, file: "/music/exports/Song.m4a".to_string() };
    assert_eq!(last_export_from_text(&last_export_to_text(&last)), last);
    assert!(same_as_last_file(&last, "Other").contains("Other.m4a"));
    let mut last = last;
    last.options.format = Format::Aiff;
    assert!(same_as_last_file(&last, "Other").contains("Other.aif"));
}

#[test]
fn export190ka_size_estimate_and_fl_mask() {
    let mut o = Options::default();
    o.sample_rate = 48000.0;
    o.format = Format::Aiff;
    o.aiff_bits = 24;
    assert_eq!(estimated_bytes(&o, 10.0), (10.0 * 48000.0 * 2.0 * 3.0) as i64 + 54);
    o.channels = Channels::MonoMerged;
    o.aiff_bits = 16;
    assert_eq!(estimated_bytes(&o, 10.0), (10.0 * 48000.0 * 2.0) as i64 + 54);
    let mut m = Options::default();
    m.format = Format::Aac;
    m.aac_kbps = 128;
    assert_eq!(estimated_bytes(&m, 60.0), 960_000);
    let mut both = m.clone();
    both.more_formats = 1u32 << Format::Aiff as u32;
    o.channels = Channels::Stereo;
    o.aiff_bits = 24;
    o.sample_rate = 44100.0;
    assert_eq!(estimated_bytes(&both, 60.0), 960_000 + (60.0 * 44100.0 * 2.0 * 3.0) as i64 + 54);

    // FL's LastExportedFormats mask: M4A is bit 9 (FL's M4ABox); AIFF has no box there
    assert_eq!(fl_format_bit(Format::Aac), 0x200);
    assert_eq!(fl_format_bit(Format::Aiff), 0);
    assert_eq!(fl_format_bit(Format::Flac), 0x40);
    let w = Options::default();
    assert_eq!(with_fl_last_exported(w.clone(), 0x200).format, Format::Aac);
    assert_eq!(with_fl_last_exported(w.clone(), 0x200).more_formats, 0);
    let wm = with_fl_last_exported(w.clone(), 0x8 | 0x200);
    assert_eq!(wm.format, Format::Wav);
    assert_eq!(wm.more_formats, 1u32 << Format::Aac as u32);
    assert_eq!(fl_last_exported_mask(&wm), 0x208);
    let mut aiff_too = w.clone();
    aiff_too.more_formats = 1u32 << Format::Aiff as u32;
    assert_eq!(fl_last_exported_mask(&aiff_too), 0x8);
    assert_eq!(with_fl_last_exported(w, 0x80).format, Format::Wav); // MIDI only: WAV for the audio window
}

#[test]
fn export190ka_aac_rates() {
    assert_eq!(aac_decimation(44100.0), 1);
    assert_eq!(aac_sample_rate(44100.0), 44100.0);
    assert_eq!(aac_decimation(48000.0), 1);
    assert_eq!(aac_sample_rate(48000.0), 48000.0);
    assert_eq!(aac_decimation(88200.0), 2);
    assert_eq!(aac_sample_rate(88200.0), 44100.0);
    assert_eq!(aac_decimation(96000.0), 2);
    assert_eq!(aac_sample_rate(96000.0), 48000.0);
    assert_eq!(aac_decimation(176400.0), 4);
    assert_eq!(aac_sample_rate(176400.0), 44100.0);
    assert_eq!(aac_decimation(192000.0), 4);
    assert_eq!(aac_sample_rate(192000.0), 48000.0);
    assert_eq!(aac_decimation(22050.0), 0);
    assert_eq!(aac_sample_rate(32000.0), 0.0);
}

#[test]
fn export190ka_decimate_keeps_the_band_and_its_timing() {
    // 1 kHz at 96 kHz halved: the same sine at 48 kHz, in time (no delay), to the 16-bit noise floor
    {
        let inp = test_sine(1000.0, 96000.0, 96000, 0.5);
        let out = decimate(&inp, 96000.0, 2);
        let want = test_sine(1000.0, 48000.0, 48000, 0.5);
        assert_eq!(out.len(), 48000);
        let mut worst: f64 = 0.0;
        for i in 2000..46000 {
            worst = worst.max((out[i] - want[i]).abs() as f64);
        }
        assert!(worst < 2.0e-5, "{worst}");
    }
    // the same for 192 -> 48 kHz (two stages) and odd lengths
    {
        let inp = test_sine(440.0, 192000.0, 192001, 0.5);
        let out = decimate(&inp, 192000.0, 4);
        let want = test_sine(440.0, 48000.0, 48001, 0.5);
        assert_eq!(out.len(), 48001);
        let mut worst: f64 = 0.0;
        for i in 2000..46000 {
            worst = worst.max((out[i] - want[i]).abs() as f64);
        }
        assert!(worst < 2.0e-5, "{worst}");
    }
    // flat to 19 kHz at 88.2 -> 44.1 kHz (within 0.05 dB)
    {
        let inp = test_sine(19000.0, 88200.0, 88200, 0.5);
        let out = decimate(&inp, 88200.0, 2);
        let level = level_rms(&out, 4000, 40000) / level_rms(&inp, 8000, 80000);
        assert!((20.0 * level.log10()).abs() < 0.05);
    }
    // what would fold into the kept band is gone
    {
        let a = decimate(&test_sine(30000.0, 96000.0, 96000, 0.5), 96000.0, 2);
        let b = decimate(&test_sine(80000.0, 192000.0, 192000, 0.5), 192000.0, 4);
        let b2 = decimate(&test_sine(60000.0, 192000.0, 192000, 0.5), 192000.0, 4);
        let c = decimate(&test_sine(23000.0, 88200.0, 88200, 0.5), 88200.0, 2);
        assert!(20.0 * (level_rms(&a, 4000, 44000) / 0.3536).log10() < -85.0);
        assert!(20.0 * (level_rms(&b, 4000, 44000) / 0.3536).log10() < -85.0);
        assert!(20.0 * (level_rms(&b2, 4000, 44000) / 0.3536).log10() < -85.0);
        assert!(20.0 * (level_rms(&c, 4000, 40000) / 0.3536).log10() < -85.0);
    }
    // factor 1 (and nonsense) leaves the samples as they are
    let x = vec![0.1f32, -0.2, 0.3];
    assert_eq!(decimate(&x, 48000.0, 1), x);
    assert_eq!(decimate(&x, 48000.0, 3), x);
    assert!(decimate(&[], 96000.0, 2).is_empty());
}
