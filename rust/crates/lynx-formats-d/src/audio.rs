//! Decoded audio, the Rust stand-in for what a JUCE `AudioFormatReader` hands the sample library:
//! planar float channels, all the same length, in −1 … 1.

/// One decoded sample file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecodedAudio {
    pub sample_rate: f64,
    pub bits_per_sample: u16,
    /// The source was floating point (the channels are floats either way).
    pub uses_floating_point_data: bool,
    /// Planar channels.
    pub channels: Vec<Vec<f32>>,
}

impl DecodedAudio {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }

    /// Reads `num_samples` frames from `start` into `dest` (one slice per destination channel),
    /// zero past the end and repeating the last channel, as the C++ readers do.
    pub fn read(&self, dest: &mut [&mut [f32]], start: i64, num_samples: usize) {
        for (c, channel) in dest.iter_mut().enumerate() {
            let source = self
                .channels
                .get(c)
                .or_else(|| self.channels.last());
            for (i, out) in channel.iter_mut().take(num_samples).enumerate() {
                let index = start + i as i64;
                *out = match source {
                    Some(source) if index >= 0 && (index as usize) < source.len() => {
                        source[index as usize]
                    }
                    _ => 0.0,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_zero_outside_and_repeats_the_last_channel() {
        let audio = DecodedAudio {
            sample_rate: 44100.0,
            bits_per_sample: 32,
            uses_floating_point_data: true,
            channels: vec![vec![0.1, 0.2, 0.3], vec![0.4]],
        };
        let mut a = [0.0f32; 4];
        let mut b = [0.0f32; 4];
        let mut c = [0.0f32; 4];
        {
            let mut dest: [&mut [f32]; 3] = [&mut a, &mut b, &mut c];
            audio.read(&mut dest, 1, 4);
        }
        assert_eq!(a, [0.2, 0.3, 0.0, 0.0]);
        assert_eq!(b, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(c, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(audio.frames(), 3);
        assert_eq!(audio.num_channels(), 2);
    }

    #[test]
    fn reads_silence_with_no_channels_before_the_start_and_short_destinations() {
        let empty = DecodedAudio::default();
        assert_eq!(empty.frames(), 0);
        assert_eq!(empty.num_channels(), 0);
        let mut a = [1.0f32; 2];
        {
            let mut dest: [&mut [f32]; 1] = [&mut a];
            empty.read(&mut dest, 0, 2);
        }
        assert_eq!(a, [0.0, 0.0]); // no source channel: zeros

        let audio = DecodedAudio { channels: vec![vec![1.0, 2.0]], ..Default::default() };
        let mut b = [9.0f32; 3];
        {
            let mut dest: [&mut [f32]; 1] = [&mut b];
            audio.read(&mut dest, -2, 3);
        }
        assert_eq!(b, [0.0, 0.0, 1.0]); // frames -2 and -1 are before the start: zeros

        let mut c = [9.0f32; 1];
        {
            let mut dest: [&mut [f32]; 1] = [&mut c];
            audio.read(&mut dest, 0, 5);
        }
        assert_eq!(c, [1.0]); // a short destination gets only its own length
    }
}
