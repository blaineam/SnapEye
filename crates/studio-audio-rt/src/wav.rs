//! Writing and reading mono 32-bit float WAV files, one per input, for multitrack recording.
//! The header is rewritten as data arrives so a file is playable even if the show crashes.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const HEADER: u64 = 44;

pub struct WavWriter<W: Write + Seek> {
    out: W,
    rate: u32,
    frames: u64,
}

impl WavWriter<File> {
    pub fn create(path: &Path, sample_rate: u32) -> io::Result<Self> {
        WavWriter::new(File::create(path)?, sample_rate)
    }
}

impl<W: Write + Seek> WavWriter<W> {
    pub fn new(out: W, sample_rate: u32) -> io::Result<Self> {
        let mut w = WavWriter {
            out,
            rate: sample_rate,
            frames: 0,
        };
        w.header()?;
        Ok(w)
    }

    fn header(&mut self) -> io::Result<()> {
        let data = (self.frames * 4) as u32;
        let o = &mut self.out;
        o.seek(SeekFrom::Start(0))?;
        o.write_all(b"RIFF")?;
        o.write_all(&(36 + data).to_le_bytes())?;
        o.write_all(b"WAVEfmt ")?;
        o.write_all(&16u32.to_le_bytes())?;
        o.write_all(&3u16.to_le_bytes())?; // IEEE float
        o.write_all(&1u16.to_le_bytes())?; // mono
        o.write_all(&self.rate.to_le_bytes())?;
        o.write_all(&(self.rate * 4).to_le_bytes())?;
        o.write_all(&4u16.to_le_bytes())?;
        o.write_all(&32u16.to_le_bytes())?;
        o.write_all(b"data")?;
        o.write_all(&data.to_le_bytes())?;
        o.seek(SeekFrom::Start(HEADER + self.frames * 4))?;
        Ok(())
    }

    pub fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        self.out.write_all(&bytes)?;
        self.frames += samples.len() as u64;
        Ok(())
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Fix the header so the file is complete up to here.
    pub fn flush_header(&mut self) -> io::Result<()> {
        self.header()?;
        self.out.flush()
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.flush_header()?;
        Ok(self.out)
    }
}

/// Read a file written by [`WavWriter`] (or any mono float32 WAV with a plain 44-byte header).
pub fn read(mut r: impl Read) -> io::Result<(u32, Vec<f32>)> {
    let mut all = vec![];
    r.read_to_end(&mut all)?;
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a mono float32 WAV");
    if all.len() < 44 || &all[0..4] != b"RIFF" || &all[8..12] != b"WAVE" {
        return Err(bad());
    }
    let fmt = u16::from_le_bytes([all[20], all[21]]);
    let ch = u16::from_le_bytes([all[22], all[23]]);
    let bits = u16::from_le_bytes([all[34], all[35]]);
    if fmt != 3 || ch != 1 || bits != 32 {
        return Err(bad());
    }
    let rate = u32::from_le_bytes([all[24], all[25], all[26], all[27]]);
    let len = u32::from_le_bytes([all[40], all[41], all[42], all[43]]) as usize;
    let data = &all[44..(44 + len).min(all.len())];
    Ok((
        rate,
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn what_is_written_reads_back_exactly() {
        let mut w = WavWriter::new(Cursor::new(vec![]), 48_000).unwrap();
        w.write(&[0.0, 0.5, -0.25]).unwrap();
        w.write(&[1.0]).unwrap();
        let c = w.finish().unwrap();
        let (rate, s) = read(Cursor::new(c.into_inner())).unwrap();
        assert_eq!((rate, s), (48_000, vec![0.0, 0.5, -0.25, 1.0]));
    }

    #[test]
    fn the_file_is_playable_after_a_header_flush_without_finishing() {
        let mut w = WavWriter::new(Cursor::new(vec![]), 44_100).unwrap();
        w.write(&[0.5; 100]).unwrap();
        w.flush_header().unwrap();
        let bytes = w.out.get_ref().clone();
        let (_, s) = read(Cursor::new(bytes)).unwrap();
        assert_eq!(s.len(), 100);
    }

    #[test]
    fn junk_is_rejected() {
        assert!(read(Cursor::new(vec![0u8; 10])).is_err());
    }
}
