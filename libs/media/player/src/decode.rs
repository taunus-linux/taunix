//! A file as blocks of interleaved 16 bit samples.
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::{Error, SeekErrorKind};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

pub struct Block {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

pub struct Source {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    /// a seek went to the end of the file: there is nothing more to read
    ended: bool,
}

impl Source {
    pub fn open(path: &Path) -> Result<Source, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let format = symphonia::default::get_probe()
            .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| e.to_string())?
            .format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or("no sound in the file")?;
        let (track, params) = (track.id, track.codec_params.clone());
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| e.to_string())?;
        Ok(Source { format, decoder, track, ended: false })
    }

    /// The next block; None at the end.
    pub fn next(&mut self) -> Result<Option<Block>, String> {
        while !self.ended {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(None)
                }
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(audio) => {
                    let spec = *audio.spec();
                    let mut buf = SampleBuffer::<i16>::new(audio.capacity() as u64, spec);
                    buf.copy_interleaved_ref(audio);
                    return Ok(Some(Block {
                        rate: spec.rate,
                        channels: spec.channels.count() as u16,
                        samples: buf.samples().to_vec(),
                    }));
                }
                // one bad packet is not the end of the song
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(None)
    }

    /// Go to `secs`; at or past the end the file is just over (mp3, flac, m4a and aac report that
    /// as an error).
    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let to = SeekTo::Time { time: Time::from(secs.max(0.0)), track_id: Some(self.track) };
        self.ended = match self.format.seek(SeekMode::Accurate, to) {
            Ok(_) => false,
            Err(Error::SeekError(SeekErrorKind::OutOfRange)) => true,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => true,
            Err(e) => return Err(e.to_string()),
        };
        self.decoder.reset();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.1 s of silence: 8 kHz, mono, 16 bit
    fn wav() -> Vec<u8> {
        let data = 1600u32;
        let mut w = b"RIFF".to_vec();
        w.extend((36 + data).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend([1, 0, 1, 0]);
        w.extend(8000u32.to_le_bytes());
        w.extend(16000u32.to_le_bytes());
        w.extend([2, 0, 16, 0]);
        w.extend(b"data");
        w.extend(data.to_le_bytes());
        w.resize(w.len() + data as usize, 0);
        w
    }

    #[test]
    fn seeking_past_the_end_ends_the_file() {
        let path = std::env::temp_dir().join(format!("taunus-seek-{}.wav", std::process::id()));
        std::fs::write(&path, wav()).unwrap();
        let mut source = Source::open(&path).unwrap();
        source.seek(60.0).unwrap();
        assert!(source.next().unwrap().is_none());
        source.seek(0.0).unwrap();
        assert!(source.next().unwrap().is_some());
        std::fs::remove_file(&path).unwrap();
    }
}
