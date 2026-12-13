//! Port of the Euclidean fill panel's state in `src/ui/ChannelRackComponent.cpp` (`EuclideanPanel`): the channel and
//! pattern it edits, the three values, the preview and the accept / cancel restore. The JUCE window and its ring
//! painting stay the host (the ring's rhythm is [`EuclideanPanel::rhythm`]).

use lynx_core::song::pattern::Pattern;
use lynx_core::song::rackops::{euclidean_rhythm, pattern_steps, set_step_rhythm};
use lynx_core::song::{Note, Song};

use crate::geom::Rect;
use crate::render::{RenderHost, WindowHost, WindowSpec};

/// The panel's size (the C++ title row is 15 px taller than the old one).
pub const WIDTH: i32 = 380;
pub const HEIGHT: i32 = 330 + 15;

#[derive(Clone, Debug, PartialEq)]
pub struct EuclideanPanel {
    pub channel: i32,
    pub pattern: i32,
    pub steps: i32,
    pub pulses: i32,
    pub length: i32,
    pub rotation: i32,
    /// The pattern's notes when the panel opened.
    pub originals: Vec<Note>,
    pub done: bool,
}

impl EuclideanPanel {
    pub fn new(song: &Song, channel: i32) -> Self {
        let channel = channel.clamp(0, (song.channels.size() as i32 - 1).max(0));
        let pattern = song.current_pattern;
        let p = &song.patterns[pattern as usize];
        Self {
            channel,
            pattern,
            steps: pattern_steps(song, p),
            pulses: 5,
            length: 16,
            rotation: 0,
            originals: p.notes.vec().to_vec(),
            done: false,
        }
    }

    pub fn window(&self, channel_name: &str) -> WindowSpec {
        WindowSpec::tool_window(format!("Euclidean fill: {channel_name}"), WIDTH, HEIGHT)
    }

    /// Opens the panel's window on the host (the JUCE window itself stays the host's).
    pub fn show(&self, channel_name: &str, host: &mut dyn WindowHost) {
        host.open_window(self.window(channel_name));
    }

    /// The ring of steps as the C++ paints it: first step at the top, 50 px from the centre, 12 px dots;
    /// step 0 outlined. `on` / `off` / `first` are the theme colours.
    pub fn paint_ring(&self, host: &mut dyn RenderHost, on: u32, off: u32, first: u32) {
        let rhythm = self.rhythm();
        let n = rhythm.len() as i32;
        if n == 0 {
            return;
        }
        let (cx, cy) = (WIDTH / 2, 150 + 15 + 60);
        for (i, &hit) in rhythm.iter().enumerate() {
            let angle = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            let x = (cx as f64 + angle.sin() * 50.0).round() as i32;
            let y = (cy as f64 - angle.cos() * 50.0).round() as i32;
            let dot = Rect::new(x - 6, y - 6, 12, 12);
            host.fill_rect(dot, if hit { on } else { off });
            if i == 0 {
                host.stroke_rect(dot.expanded(2, 2), first);
            }
        }
    }

    pub fn rhythm(&self) -> Vec<bool> {
        euclidean_rhythm(self.pulses, self.length, self.rotation)
    }

    /// The sliders' ranges: (label, low, high, value).
    pub fn sliders(&self) -> [(&'static str, i32, i32, i32); 3] {
        [
            ("Pulses", 0, 32, self.pulses),
            ("Length (steps)", 1, 32, self.length),
            ("Rotation", -16, 16, self.rotation),
        ]
    }

    pub fn set_pulses(&mut self, value: i32) {
        self.pulses = value.clamp(0, 32);
    }

    pub fn set_length(&mut self, value: i32) {
        self.length = value.clamp(1, 32);
    }

    pub fn set_rotation(&mut self, value: i32) {
        self.rotation = value.clamp(-16, 16);
    }

    fn pattern_mut<'a>(&self, song: &'a mut Song) -> Option<&'a mut Pattern> {
        song.patterns.get_mut(self.pattern as usize)
    }

    pub fn restore(&self, song: &mut Song) {
        if let Some(p) = self.pattern_mut(song) {
            p.notes = self.originals.clone().into();
        }
    }

    /// The pattern shown with the current rhythm (the panel's preview).
    pub fn preview(&self, song: &mut Song) {
        let rhythm = self.rhythm();
        if let Some(p) = self.pattern_mut(song) {
            p.notes = self.originals.clone().into();
            set_step_rhythm(p, self.channel, &rhythm, self.steps);
        }
    }

    /// Accept: the originals back, then the rhythm as a real edit.
    pub fn accept(&mut self, song: &mut Song) {
        self.restore(song);
        let rhythm = self.rhythm();
        if let Some(p) = self.pattern_mut(song) {
            set_step_rhythm(p, self.channel, &rhythm, self.steps);
        }
        self.done = true;
    }

    /// Cancel (and the window closing): the pattern as it was.
    pub fn cancel(&mut self, song: &mut Song) {
        self.restore(song);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn song() -> Song {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "Kick".into(), ..Default::default() });
        let mut p = Pattern::default();
        p.length_ticks = 4 * 960;
        p.notes.push(Note { channel: 0, start: 0, length: 240, key: 60, ..Default::default() });
        s.patterns.push(p);
        s
    }

    #[test]
    fn the_panel_previews_accepts_and_restores() {
        let mut s = song();
        let before = s.patterns[0].notes.vec().to_vec();
        let mut panel = EuclideanPanel::new(&s, 0);
        assert_eq!((panel.channel, panel.pattern, panel.steps), (0, 0, 16));
        assert_eq!(panel.sliders(), [("Pulses", 0, 32, 5), ("Length (steps)", 1, 32, 16), ("Rotation", -16, 16, 0)]);
        assert_eq!(panel.rhythm().iter().filter(|&&b| b).count(), 5);
        assert_eq!(panel.window("Kick"), WindowSpec::tool_window("Euclidean fill: Kick", 380, 345));

        panel.set_pulses(4);
        panel.set_length(8);
        panel.set_rotation(2);
        panel.preview(&mut s);
        // setStepRhythm repeats the 8-step rhythm over the pattern's 16 steps (C++ RackOps.cpp:561)
        assert_eq!(s.patterns[0].notes.vec().len(), 8);
        panel.cancel(&mut s);
        assert_eq!(s.patterns[0].notes.vec(), &before[..]);

        panel.preview(&mut s);
        panel.accept(&mut s);
        assert!(panel.done);
        assert_eq!(s.patterns[0].notes.vec().len(), 8);
    }

    #[test]
    fn the_ring_paints_and_the_window_opens_on_the_host() {
        use crate::render::{DisplayList, Draw, FakeHost};
        let s = song();
        let panel = EuclideanPanel::new(&s, 0);
        let mut list = DisplayList::new(7);
        panel.paint_ring(&mut list, 0xffff0000, 0xff222222, 0xffffffff);
        // 16 dots (5 lit), step 0 at the top of the ring and outlined
        assert_eq!(list.commands.iter().filter(|c| matches!(c, Draw::FillRect(_, 0xffff0000))).count(), 5);
        assert_eq!(list.commands.iter().filter(|c| matches!(c, Draw::FillRect(_, 0xff222222))).count(), 11);
        assert_eq!(list.commands[0], Draw::FillRect(Rect::new(184, 169, 12, 12), 0xffff0000));
        assert_eq!(list.commands[1], Draw::StrokeRect(Rect::new(182, 167, 16, 16), 0xffffffff));
        let mut fake = FakeHost::default();
        panel.show("Kick", &mut fake);
        assert_eq!(fake.windows, vec![WindowSpec::tool_window("Euclidean fill: Kick", 380, 345)]);
    }

    #[test]
    fn the_values_are_clamped() {
        let s = song();
        let mut panel = EuclideanPanel::new(&s, 0);
        panel.set_pulses(99);
        panel.set_length(0);
        panel.set_rotation(-99);
        assert_eq!((panel.pulses, panel.length, panel.rotation), (32, 1, -16));
        panel.set_pulses(-1);
        panel.set_length(99);
        panel.set_rotation(99);
        assert_eq!((panel.pulses, panel.length, panel.rotation), (0, 32, 16));
        // a channel index past the end is clamped to the last channel
        assert_eq!(EuclideanPanel::new(&s, 9).channel, 0);
    }
}
