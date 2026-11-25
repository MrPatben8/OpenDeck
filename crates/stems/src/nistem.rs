//! Native Instruments Stems (`.stem.m4a` / `.stem.mp4`): what the file says
//! about its stems.
//!
//! A stem file is an ordinary MP4 with five audio tracks: the stereo master
//! first (the only enabled track, so any player plays the mix), then four
//! stems.  A `stem` box under `moov/udta` holds JSON naming the stems and
//! giving their colours, plus mastering settings (a compressor and a
//! limiter) a player may apply to the stems' sum:
//!
//! ```json
//! {"version": 1, "stems": [{"name": "Drums", "color": "#FD4A4A"}, …],
//!  "mastering_dsp": {"compressor": {"enabled": false, …}, "limiter": {…}}}
//! ```
//!
//! Only the box is read here; the audio is the decoder's.  The file is
//! untrusted: box sizes are checked against the file, the box is capped at
//! [`STEM_BOX_MAX`] and names are trimmed and capped.

use anyhow::{bail, Context, Result};
use std::io::{Read, Seek, SeekFrom};

/// The largest `stem` box read (real ones are about 500 bytes).
pub const STEM_BOX_MAX: u64 = 64 * 1024;
/// Characters kept of a stem name.
pub const NAME_MAX: usize = 24;

/// What a stem file's `stem` box says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemInfo {
    /// The stems' names in track order, as given (trimmed, capped); empty
    /// when the box names none.
    pub names: Vec<String>,
    /// The stems' colours (`#RRGGBB`) in track order, where given.
    pub colors: Vec<Option<String>>,
    /// The file asks for its mastering compressor or limiter on the
    /// stems' sum.  (Not applied by OpenDeck; noted in the log.)
    pub mastering: bool,
}

/// The `stem` box of the MP4 in `r`, or `None` when it has none (an
/// ordinary `.m4a`, or not an MP4 at all).
pub fn read<R: Read + Seek>(r: &mut R) -> Result<Option<StemInfo>> {
    let len = r.seek(SeekFrom::End(0))?;
    // An MP4 starts with its `ftyp` box; anything else is not one.
    let mut head = [0u8; 8];
    r.seek(SeekFrom::Start(0))?;
    if len < 8 || r.read_exact(&mut head).is_err() || &head[4..] != b"ftyp" { return Ok(None); }
    let Some((moov, moov_end)) = find(r, 0, len, b"moov")? else { return Ok(None) };
    let Some((udta, udta_end)) = find(r, moov, moov_end, b"udta")? else { return Ok(None) };
    let Some((stem, stem_end)) = find(r, udta, udta_end, b"stem")? else { return Ok(None) };
    let n = stem_end - stem;
    if n > STEM_BOX_MAX { bail!("stem box of {n} bytes (at most {STEM_BOX_MAX})"); }
    r.seek(SeekFrom::Start(stem))?;
    let mut json = vec![0u8; n as usize];
    r.read_exact(&mut json).context("stem box")?;
    parse(&json).map(Some)
}

/// The JSON of a `stem` box.
pub fn parse(json: &[u8]) -> Result<StemInfo> {
    let v: serde_json::Value = serde_json::from_slice(json).context("stem box JSON")?;
    let stems = v.get("stems").and_then(|s| s.as_array()).map(Vec::as_slice).unwrap_or_default();
    let names = stems.iter().map(|s| {
        let n = s.get("name").and_then(|n| n.as_str()).unwrap_or("").trim();
        n.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect::<String>()
    }).collect();
    let colors = stems.iter().map(|s| {
        s.get("color").and_then(|c| c.as_str())
            .filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit()))
            .map(str::to_string)
    }).collect();
    let on = |k: &str| v.pointer(&format!("/mastering_dsp/{k}/enabled")).and_then(|e| e.as_bool()).unwrap_or(false);
    Ok(StemInfo { names, colors, mastering: on("compressor") || on("limiter") })
}

/// The first box of type `kind` among the boxes in `[start, end)`: the
/// start and end of its payload.
fn find<R: Read + Seek>(r: &mut R, start: u64, end: u64, kind: &[u8; 4]) -> Result<Option<(u64, u64)>> {
    let mut pos = start;
    while pos + 8 <= end {
        r.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 8];
        r.read_exact(&mut h).context("box header")?;
        let mut size = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        let mut header = 8;
        if size == 1 {
            let mut big = [0u8; 8];
            r.read_exact(&mut big).context("box size")?;
            size = u64::from_be_bytes(big);
            header = 16;
        } else if size == 0 {
            size = end - pos;   // to the end of the enclosing box
        }
        if size < header || pos + size > end {
            bail!("box {:?} at {pos}: size {size} runs past its container", String::from_utf8_lossy(&h[4..]));
        }
        if &h[4..] == kind { return Ok(Some((pos + header, pos + size))); }
        pos += size;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    const JSON: &str = r##"{"mastering_dsp": {"compressor": {"enabled": false, "ratio": 4.0}, "limiter": {"enabled": false}},
        "version": 1, "stems": [{"color": "#FD4A4A", "name": "Drums"}, {"color": "#FFFF00", "name": "Bass"},
        {"color": "#00E8E8", "name": "Synths"}, {"color": "#AD65FF", "name": "Vox"}]}"##;

    fn file(udta: &[u8]) -> Vec<u8> {
        let mut f = bx(b"ftyp", b"M4A \0\0\0\0");
        f.extend(bx(b"mdat", &[0u8; 100]));
        let mut moov = bx(b"mvhd", &[0u8; 100]);
        moov.extend(bx(b"trak", &[0u8; 20]));
        moov.extend(bx(b"udta", udta));
        f.extend(bx(b"moov", &moov));
        f
    }

    /// The box as Traktor writes it: names, colours, mastering off.
    #[test]
    fn reads_the_stem_box() {
        let mut udta = bx(b"meta", &[0u8; 30]);
        udta.extend(bx(b"stem", JSON.as_bytes()));
        let got = read(&mut Cursor::new(file(&udta))).unwrap().expect("a stem file");
        assert_eq!(got.names, ["Drums", "Bass", "Synths", "Vox"]);
        assert_eq!(got.colors[0].as_deref(), Some("#FD4A4A"));
        assert!(!got.mastering);
    }

    /// An ordinary m4a (no stem box), and not an MP4 at all: no stems.
    #[test]
    fn a_plain_m4a_has_none() {
        assert_eq!(read(&mut Cursor::new(file(&bx(b"meta", &[0u8; 30])))).unwrap(), None);
        assert_eq!(read(&mut Cursor::new(b"ID3 not an mp4".to_vec())).unwrap(), None);
    }

    /// Damaged files are refused, not guessed at: a box running past its
    /// container, a huge stem box, bad JSON.  Odd names are cleaned up.
    #[test]
    fn untrusted_boxes_are_checked() {
        let mut bad = file(&bx(b"stem", JSON.as_bytes()));
        let n = bad.len();
        bad[n - JSON.len() - 8..n - JSON.len() - 4].copy_from_slice(&10_000u32.to_be_bytes());
        assert!(read(&mut Cursor::new(bad)).is_err());
        let huge = vec![b' '; STEM_BOX_MAX as usize + 1];
        assert!(read(&mut Cursor::new(file(&bx(b"stem", &huge)))).is_err());
        assert!(read(&mut Cursor::new(file(&bx(b"stem", b"{not json")))).is_err());
        let odd = parse(br#"{"stems": [{"name": "  A very long stem name indeed, too long  "}, {"name": "x\ny"}, {}],
                             "mastering_dsp": {"limiter": {"enabled": true}}}"#).unwrap();
        assert_eq!(odd.names, ["A very long stem name in", "xy", ""]);
        assert_eq!(odd.colors, [None, None, None]);
        assert!(odd.mastering);
    }
}
