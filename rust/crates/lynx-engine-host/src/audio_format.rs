//! The JUCE `InputStream` / `AudioFormatReader` surface the format readers of `src/engine` use, without
//! JUCE: a byte stream and a decoded-audio reader, plus the shared channel-reading rule.

/// `juce::InputStream`.
pub trait InputStream {
    fn read(&mut self, buffer: &mut [u8]) -> usize;
    fn position(&self) -> u64;
    fn set_position(&mut self, position: u64);
    fn total_length(&self) -> u64;
    /// Reads from the current position to the end (at most `max` bytes).
    fn read_into_memory(&mut self, max: usize) -> Vec<u8> {
        let left = (self.total_length().saturating_sub(self.position()) as usize).min(max);
        let mut out = vec![0u8; left];
        let n = self.read(&mut out);
        out.truncate(n);
        out
    }
}

/// A stream over bytes in memory (the tests and the callers that already have the file).
pub struct MemoryStream<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> MemoryStream<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }
}

impl InputStream for MemoryStream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> usize {
        let n = buffer.len().min(self.data.len() - self.at);
        buffer[..n].copy_from_slice(&self.data[self.at..self.at + n]);
        self.at += n;
        n
    }
    fn position(&self) -> u64 {
        self.at as u64
    }
    fn set_position(&mut self, position: u64) {
        self.at = (position as usize).min(self.data.len());
    }
    fn total_length(&self) -> u64 {
        self.data.len() as u64
    }
}

/// `juce::AudioFormatReader`: the decoded audio's description and a read of any range.
pub trait AudioReader {
    fn sample_rate(&self) -> f64;
    fn bits_per_sample(&self) -> i32;
    fn uses_floating_point_data(&self) -> bool;
    fn num_channels(&self) -> usize;
    fn length_in_samples(&self) -> i64;
    fn metadata(&self) -> &[(String, String)];
    /// Fills each destination channel's `[start_offset, start_offset + num_samples)` from the file at
    /// `start_sample_in_file`; a missing channel is skipped, and past the file's end reads 0.
    fn read_samples(
        &mut self,
        dest_channels: &mut [Option<&mut [f32]>],
        start_offset_in_dest_buffer: usize,
        start_sample_in_file: i64,
        num_samples: usize,
    ) -> bool;
}

/// The reader of a decoded file's channel buffers (NCW / WavPack / MP3 all read the same way: a
/// destination channel past the source's last one repeats the last source channel).
pub struct ChannelsReader {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
    pub bits_per_sample: i32,
    pub metadata: Vec<(String, String)>,
}

impl AudioReader for ChannelsReader {
    fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
    fn bits_per_sample(&self) -> i32 {
        self.bits_per_sample
    }
    fn uses_floating_point_data(&self) -> bool {
        true
    }
    fn num_channels(&self) -> usize {
        self.channels.len()
    }
    fn length_in_samples(&self) -> i64 {
        self.channels.first().map(|c| c.len() as i64).unwrap_or(0)
    }
    fn metadata(&self) -> &[(String, String)] {
        &self.metadata
    }
    fn read_samples(
        &mut self,
        dest_channels: &mut [Option<&mut [f32]>],
        start_offset_in_dest_buffer: usize,
        start_sample_in_file: i64,
        num_samples: usize,
    ) -> bool {
        if self.channels.is_empty() {
            return true;
        }
        for (c, dest) in dest_channels.iter_mut().enumerate() {
            let Some(dest) = dest else { continue };
            let source = &self.channels[c.min(self.channels.len() - 1)];
            for i in 0..num_samples {
                let index = start_sample_in_file + i as i64;
                dest[start_offset_in_dest_buffer + i] =
                    if index >= 0 && index < source.len() as i64 { source[index as usize] } else { 0.0 };
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_stream_reads_and_seeks() {
        let data = b"hello world";
        let mut s = MemoryStream::new(data);
        let mut buf = [0u8; 5];
        assert_eq!(s.read(&mut buf), 5);
        assert_eq!(&buf, b"hello");
        assert_eq!(s.position(), 5);
        s.set_position(6);
        assert_eq!(s.read_into_memory(usize::MAX), b"world");
        s.set_position(100);
        assert_eq!(s.read_into_memory(10), b"");
    }

    #[test]
    fn a_reader_repeats_the_last_channel_and_zeroes_past_the_end() {
        let mut r = ChannelsReader { channels: vec![vec![0.5, 0.25], vec![0.1, 0.2]], sample_rate: 44100.0, bits_per_sample: 32, metadata: vec![] };
        let mut a = [9.0f32; 4];
        let mut b = [9.0f32; 4];
        let mut c = [9.0f32; 4];
        let mut dest: [Option<&mut [f32]>; 3] = [Some(&mut a), Some(&mut b), Some(&mut c)];
        assert!(r.read_samples(&mut dest, 1, 1, 3));
        assert_eq!(a, [9.0, 0.25, 0.0, 0.0]);
        assert_eq!(b, [9.0, 0.2, 0.0, 0.0]);
        assert_eq!(c, [9.0, 0.2, 0.0, 0.0]); // the last source channel
        assert_eq!(r.length_in_samples(), 2);
        assert_eq!(r.num_channels(), 2);
        assert!(r.uses_floating_point_data());
    }
}
