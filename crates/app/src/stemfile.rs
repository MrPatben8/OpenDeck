//! Stems from a Native Instruments stem file (`.stem.m4a` / `.stem.mp4`):
//! the stems are in the track itself.
//!
//! A stem file is an MP4 with five AAC tracks: the master (what the deck
//! decodes and plays as the track, since it is the file's default track)
//! and four stems, named in its `stem` box (`opendeck_stems::nistem`).
//! The stems are decoded here with the deck's own decoder settings (AAC
//! without a gapless trim, as `SymphoniaDecoder` does) and converted to the
//! deck rate with the same converter as the track, so each stem lines up
//! with the deck's decode sample for sample: no stick, no index, no offset
//! to measure.  That is still checked: once decoded, the stems' sum must
//! match the deck's decode with no offset (`stems::align_by`), or the stems
//! are refused and the original plays on.
//!
//! The bank fills from the top while it is published on the job, so the
//! stems play within a moment of a load, as a stick's prepared stems do.
//! The four keys show the file's own names for its stems.  The file's
//! mastering settings (a compressor and limiter on the stems' sum) are not
//! applied; a file that turns them on says so in the log.

use crate::stems::{self, StemBank, SPLIT_SCALE};
use anyhow::{bail, ensure, Context, Result};
use opendeck_stems::nistem;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use symphonia::core::{
    codecs::audio::{AudioDecoder, AudioDecoderOptions},
    formats::{probe::Hint, FormatOptions, TrackType},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
};

/// Where a stem file's bytes are: a local file, or a file fetched over
/// LINK, read from the bytes the deck's own decode read.
pub enum Source {
    Path(PathBuf),
    Mem(opendeck_decode::growing::Growing),
}

impl Source {
    fn open(&self) -> Result<Box<dyn MediaSource>> {
        Ok(match self {
            Source::Path(p) => Box::new(std::fs::File::open(p).with_context(|| p.display().to_string())?),
            Source::Mem(g) => Box::new(g.share()),
        })
    }

    fn ext(&self) -> &str {
        match self {
            Source::Path(p) => p.extension().and_then(|e| e.to_str()).unwrap_or("m4a"),
            Source::Mem(_) => "m4a",
        }
    }
}

/// Could `name` be a stem file?  (An MP4 by its extension; only these are
/// opened to look for a `stem` box.)
pub fn could_be(name: &Path) -> bool {
    name.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("m4a") || e.eq_ignore_ascii_case("mp4"))
}

/// Is the local file at `path` a stem file?  (Reads its box headers.)
pub fn is_stem_file(path: &Path) -> bool {
    could_be(path) && std::fs::File::open(path).ok().and_then(|mut f| nistem::read(&mut f).ok().flatten()).is_some()
}

/// The keys for the file's stems: its own names in capitals, the default
/// four ([`stems::FOUR`]) where it names none.
pub fn labels(info: &nistem::StemInfo, n: usize) -> stems::Labels {
    let fallback = stems::default_labels(n);
    (0..n).map(|i| match info.names.get(i).filter(|_| info.names.len() == n) {
        Some(s) if !s.is_empty() => s.to_uppercase(),
        _ => fallback[i].clone(),
    }).collect()
}

/// Frames converted before each write to the bank.
const STEP_FRAMES: usize = 16_384;

/// One stem track: its decoder and its converter to the deck rate.
struct Lane {
    id: u32,
    dec: Box<dyn AudioDecoder>,
    header_sr: u32,
    rs: Option<crate::audio::StreamResampler>,
    /// The rate decided (from the first decoded packet, as a load does).
    rate: Option<u32>,
    /// Deck-rate stereo not yet in the bank.
    pending: Vec<f32>,
    /// The last packet's frames, for the silence a bad packet leaves.
    last_frames: usize,
    buf: Vec<f32>,
}

impl Lane {
    /// Stereo at the stem's own rate into the deck-rate queue.
    fn push(&mut self, stereo: &[f32], deck_sr: u32) -> Result<()> {
        let r = *self.rate.get_or_insert(self.header_sr);
        if r != deck_sr && self.rs.is_none() { self.rs = Some(crate::audio::StreamResampler::new(r, deck_sr, 2)?); }
        match self.rs.as_mut() {
            Some(rs) => { let out = rs.push(stereo)?; self.pending.extend_from_slice(&out); }
            None => self.pending.extend_from_slice(stereo),
        }
        Ok(())
    }
}

/// Build the bank for a stem file the deck has just loaded as `track`
/// (interleaved stereo at `deck_sr`).  `Ok(None)`: the file is not a stem
/// file.  With a `job`, the bank is published there once it has stems in
/// it, and fills from the top.
pub fn load(src: &Source, track: &Arc<crate::pcm::Pcm>, deck_sr: u32, ch: usize, job: Option<&crate::separate::Job>) -> Result<Option<Arc<StemBank>>> {
    ensure!(ch == 2, "stems need a stereo deck (deck has {ch} channels)");
    let t0 = opendeck_types::time::Instant::now();
    let mut r = src.open()?;
    let Some(info) = nistem::read(&mut r)? else { return Ok(None) };
    r.seek(SeekFrom::Start(0))?;
    let mut hint = Hint::new();
    hint.with_extension(src.ext());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, MediaSourceStream::new(r, Default::default()), FormatOptions::default(), MetadataOptions::default())
        .context("stem file")?;
    // The master is the track the deck plays (its default); the stems are
    // the other audio tracks, in file order.
    let master = format.default_track(TrackType::Audio).map(|t| t.id);
    let mut lanes = Vec::new();
    for t in format.tracks() {
        let Some(p) = t.codec_params.as_ref().and_then(|p| p.audio()) else { continue };
        if Some(t.id) == master { continue; }
        // As the deck decodes the master: no gapless trim (the decoder's
        // choice for everything but Vorbis), so the timelines match.
        let dec = symphonia::default::get_codecs()
            .make_audio_decoder(p, &AudioDecoderOptions::default().gapless(false))
            .with_context(|| format!("stem track {}", t.id))?;
        lanes.push(Lane { id: t.id, dec, header_sr: p.sample_rate.unwrap_or(44_100), rs: None, rate: None,
                          pending: Vec::new(), last_frames: 1024, buf: Vec::new() });
    }
    ensure!(lanes.len() == stems::MAX_STEMS, "a stem file has {} stem tracks; this one has {}", stems::MAX_STEMS, lanes.len());
    let labels = labels(&info, lanes.len());
    if info.mastering { log::info!("stems: the file asks for its mastering compressor / limiter; OpenDeck plays the stems without it"); }

    let mut bank = StemBank::filling_n(track, lanes.len());
    bank.labels = labels;
    bank.prepared = true;
    // Headroom, as a split's: AAC can decode a little past full scale.
    bank.scale = SPLIT_SCALE;
    let bank = Arc::new(bank);
    let q = 32768.0 / bank.scale;
    let total = track.len().max(1);
    let mut written = 0usize;
    let mut published = false;
    let mut out: Vec<Vec<i16>> = vec![Vec::new(); lanes.len()];
    // Move `n` samples of every lane into the bank.
    let mut flush = |lanes: &mut [Lane], n: usize, written: &mut usize| {
        for (o, l) in out.iter_mut().zip(lanes.iter_mut()) {
            o.clear();
            o.extend(l.pending.drain(..n).map(|v| (v * q).round().clamp(-32768.0, 32767.0) as i16));
        }
        bank.append(&out);
        *written += n;
    };

    loop {
        if job.is_some_and(|j| j.cancel.load(Ordering::Relaxed)) { bail!("cancelled"); }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(symphonia::core::errors::Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(anyhow::anyhow!("stem file: {e}")),
        };
        let Some(lane) = lanes.iter_mut().find(|l| l.id == packet.track_id) else { continue };
        let stereo = match lane.dec.decode(&packet) {
            Ok(d) if d.frames() == 0 => continue,
            Ok(d) => {
                let chs = d.spec().channels().count();
                if lane.rate.is_none() { lane.rate = Some(crate::audio::pick_rate(lane.header_sr, Some(d.spec().rate()))); }
                d.copy_to_vec_interleaved(&mut lane.buf);
                lane.last_frames = lane.buf.len() / chs.max(1);
                crate::audio::to_stereo(std::mem::take(&mut lane.buf), chs).0
            }
            // A packet the codec can't decode: its length in silence, so
            // the stem stays on the master's timeline.
            Err(e) => { log::debug!("stems: stem track {}: skipping a bad packet ({e})", lane.id); vec![0.0; lane.last_frames * 2] }
        };
        lane.push(&stereo, deck_sr)?;
        lane.buf = stereo;
        let ready = lanes.iter().map(|l| l.pending.len()).min().unwrap_or(0);
        if ready >= STEP_FRAMES * 2 {
            flush(&mut lanes, ready, &mut written);
            if let Some(j) = job {
                if !published { let _ = j.bank.set(Arc::clone(&bank)); published = true; }
                j.progress.store((written.min(total) * 1000 / total) as u32, Ordering::Relaxed);
            }
        }
    }
    // The converters' tails, then whatever is left (the stems may differ
    // by a few frames: the shorter ones end in silence).
    for l in &mut lanes {
        if let Some(rs) = l.rs.as_mut() { let tail = rs.finish()?; l.pending.extend_from_slice(&tail); }
    }
    let longest = lanes.iter().map(|l| l.pending.len()).max().unwrap_or(0);
    for l in &mut lanes { l.pending.resize(longest, 0.0); }
    flush(&mut lanes, longest, &mut written);
    if let Some(j) = job { if !published { let _ = j.bank.set(Arc::clone(&bank)); } }
    // The stems must be as long as the master the deck decoded (within
    // 4096 frames: a few AAC frames at the deck rate).
    let slack = 2 * 4096;
    ensure!(written.abs_diff(track.len()) <= slack,
            "the stems are {:.2}s long, the track {:.2}s", written as f64 / 2.0 / deck_sr as f64, track.len() as f64 / 2.0 / deck_sr as f64);
    bank.end_at(written);
    // ... and add up to it, with no offset.
    let ns = bank.count();
    let sum = |a: usize, b: usize| -> Result<Vec<i16>> {
        Ok((a * 2..(b * 2).min(bank.len())).map(|i| {
            let s: i32 = (0..ns).map(|k| bank.sample(k, i) as i32).sum();
            s.clamp(-32768, 32767) as i16
        }).collect())
    };
    let offset = stems::align_by(track, bank.len() / 2, sum, deck_sr).context("the stems do not match the track")?;
    ensure!(offset.abs() <= 1, "the stems are {offset} frames off the track");
    if let Some(j) = job { j.progress.store(1000, Ordering::Relaxed); }
    bank.finish(deck_sr);
    log::info!("stems: stem file, {} stems [{}], {:.0}s, decoded in {:.2}s",
               ns, bank.labels.join(", "), track.len() as f64 / 2.0 / deck_sr as f64, t0.elapsed().as_secs_f64());
    Ok(Some(bank))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys: the file's names in capitals; the default four when it
    /// names none, too few, or leaves one blank.
    #[test]
    fn keys_take_the_files_names() {
        let info = |names: &[&str]| nistem::StemInfo { names: names.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        assert_eq!(&*labels(&info(&["Drums", "Bass", "Synths", "Vox"]), 4), ["DRUMS", "BASS", "SYNTHS", "VOX"]);
        assert_eq!(&*labels(&info(&[]), 4), stems::FOUR);
        assert_eq!(&*labels(&info(&["Drums", "Bass"]), 4), stems::FOUR, "names that don't match the tracks are not used");
        assert_eq!(&*labels(&info(&["Kick", "", "Keys", "Voice"]), 4), ["KICK", "BASS", "KEYS", "VOICE"]);
    }

    /// The deck's load of a stem file: the master as the track, at the
    /// deck's rate, through the deck's own decoder and converter.
    fn deck_track(file: &Path, deck_sr: u32) -> Arc<crate::pcm::Pcm> {
        use opendeck_types::Decoder;
        let mut dec = opendeck_decode::SymphoniaDecoder::open(file).unwrap();
        let mut buf = vec![0f32; 4096 * 2];
        let mut pcm = Vec::new();
        loop { match dec.decode(&mut buf).unwrap() { 0 => break, n => pcm.extend_from_slice(&buf[..n * 2]) } }
        let r = crate::audio::pick_rate(dec.sample_rate(), dec.decoded_rate());
        Arc::new(crate::pcm::Pcm::new(crate::audio::resample_interleaved(&pcm, 2, r, deck_sr).unwrap()))
    }

    /// Real stem files (`OPENDECK_STEM_FILES=<folder>`, e.g. a Traktor
    /// library): every `.stem.m4a` loads as four labelled stems that add up
    /// to the deck's decode, at 44.1 and 48 kHz, read from the file and from
    /// memory (a LINK load); prints the times.
    /// `OPENDECK_STEM_FILES=~/Music/Library cargo test --release -p opendeck-app real_stem_files -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_stem_files() {
        let Some(dir) = std::env::var_os("OPENDECK_STEM_FILES") else { return };
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path())
            .filter(|p| p.to_string_lossy().to_lowercase().ends_with(".stem.m4a")).collect();
        files.sort();
        assert!(!files.is_empty());
        for f in &files {
            assert!(is_stem_file(f), "{}", f.display());
            for deck_sr in [44_100, 48_000] {
                let track = deck_track(f, deck_sr);
                let job = crate::separate::Job::default();
                let t = opendeck_types::time::Instant::now();
                let bank = load(&Source::Path(f.clone()), &track, deck_sr, 2, Some(&job)).unwrap().expect("a stem file");
                let took = t.elapsed().as_secs_f64();
                assert!(job.bank.get().is_some_and(|b| Arc::ptr_eq(b, &bank)));
                assert_eq!((bank.count(), bank.len(), bank.complete()), (4, track.len(), true));
                assert!(bank.waves.get().is_some_and(|w| w.len() == 4));
                // How close the sum is to the master, as a level: as it is,
                // and with the one gain that fits best (a master mastered
                // louder than its stems differs by a gain, not in time).
                let (mut e, mut d, mut sm, mut ss) = (0f64, 0f64, 0f64, 0f64);
                for i in (0..track.len()).step_by(7) {
                    let s = ((0..4).map(|k| bank.sample(k, i) as f32).sum::<f32>() * bank.scale / 32768.0) as f64;
                    let m = track[i] as f64;
                    e += (s - m).powi(2);
                    d += m * m;
                    sm += s * m;
                    ss += s * s;
                }
                let g = sm / ss.max(1e-12);
                let eg = d - 2.0 * g * sm + g * g * ss;
                println!("{} @ {deck_sr}: [{}] {:.0}s track, stems in {took:.2}s, sum vs master {:.1} dB; master = sum {:+.1} dB, then {:.1} dB",
                         f.file_name().unwrap().to_string_lossy(), bank.labels.join(", "),
                         track.len() as f64 / 2.0 / deck_sr as f64, 10.0 * (e / d.max(1e-12)).log10(),
                         20.0 * g.log10(), 10.0 * (eg.max(0.0) / d.max(1e-12)).log10());
                if deck_sr == 48_000 {
                    // From memory, as a LINK load reads it: the same bank.
                    let bytes = std::fs::read(f).unwrap();
                    let (g, feed) = opendeck_decode::growing::growing(bytes.len() as u64);
                    feed.push(&bytes);
                    let mem = load(&Source::Mem(g), &track, deck_sr, 2, None).unwrap().unwrap();
                    for k in 0..4 { assert!(mem.stem(k) == bank.stem(k), "stem {k} from memory"); }
                }
            }
        }
        // An ordinary m4a is no stem file.
        let plain = tempfile::Builder::new().suffix(".m4a").tempfile().unwrap();
        std::fs::write(plain.path(), b"\0\0\0\x10ftypM4A \0\0\0\0").unwrap();
        assert!(!is_stem_file(plain.path()));
        assert!(load(&Source::Path(plain.path().into()), &Arc::new(crate::pcm::Pcm::new(vec![0.0; 8])), 48_000, 2, None).unwrap().is_none());
    }
}
