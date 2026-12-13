//! Audio device selection, switching and loss with stand-in devices (the shape of `DeviceChangeTest.cpp`).

use lynx_engine_e::audio_device::{DeviceManager, DeviceSetup, FakeBackend, FakeSpec, RecordingLatency, heard_latency_ms, output_compensation_ms};
use lynx_engine_e::device_loss::{Device, Event, ReopenRetry, Watch};

fn backend() -> FakeBackend {
    FakeBackend {
        devices: vec![
            FakeSpec::new("PipeWire", "System default", 48_000.0, 1024, 2),
            FakeSpec::new("ALSA", "hw:1", 96_000.0, 256, 8),
        ],
    }
}

#[test]
fn audio_device_switches_between_stand_ins_and_reports_its_latency() {
    let b = backend();
    let mut m = DeviceManager::default();
    let saved = DeviceSetup { type_name: "ALSA".into(), output_device: "hw:1".into(), sample_rate: 96_000.0, buffer_size: 256, ..Default::default() };
    assert!(m.open(&b, Some(&saved), false).unwrap());
    assert_eq!(m.device().unwrap().name(), "hw:1");
    assert_eq!(m.device().unwrap().active_output_channels(), 2); // asked for 2, the device has 8
    assert_eq!(m.setup_key(), "ALSA|hw:1||96000|256");

    // another device: the old one is closed, the new one open
    let other = DeviceSetup { type_name: "PipeWire".into(), output_device: "System default".into(), ..Default::default() };
    m.switch(&b, &other).unwrap();
    assert_eq!(m.device().unwrap().name(), "System default");
    assert_eq!(m.device().unwrap().sample_rate(), 48_000.0);

    // a device that refuses to open: the current one stays
    let mut b2 = backend();
    b2.devices[1].refuses = true;
    assert!(m.switch(&b2, &saved).is_err());
    assert_eq!(m.device().unwrap().name(), "System default");

    // latency: the measured round trip stands in for the driver's, plus manual and PDC
    let rec = RecordingLatency { use_measured: true, measured: [("PipeWire|System default||48000|1024".to_string(), 300)].into_iter().collect(), manual_offset: 5 };
    let l = m.current_latency(&rec, 20);
    assert_eq!((l.measured, l.manual, l.pdc), (300, 5, 20));
    assert_eq!(l.total(), 325);
    let comp = output_compensation_ms(1024, 0, 48_000.0);
    assert!((heard_latency_ms(comp, 480, 48_000.0) - (comp + 10.0)).abs() < 1e-9);
}

#[test]
fn audio_device_loss_and_reopen_state_machine() {
    let mut watch = Watch::default();
    let card = Device::new("ALSA", "hw:1");
    let onboard = Device::new("PipeWire", "System default");
    assert_eq!(watch.update(&card, |_| true), Event::None);
    // the card goes away: JUCE falls back to the onboard output
    assert_eq!(watch.update(&onboard, |d| d == &onboard), Event::Lost);
    assert_eq!(watch.lost(), &card);
    // still gone: nothing
    assert_eq!(watch.update(&onboard, |d| d == &onboard), Event::None);
    // listed again: reopen
    assert_eq!(watch.update(&onboard, |_| true), Event::Reopen);
    watch.reopened(&card);
    assert_eq!(watch.current(), &card);

    // the reopen retries: one every 2 s, given up after 10
    let mut retry = ReopenRetry::default();
    retry.lost(0.0);
    assert!(!retry.should_try(1000.0));
    assert!(retry.should_try(2000.0));
    for _ in 0..9 {
        assert!(!retry.failed());
    }
    assert!(retry.failed()); // the 10th: given up
}
