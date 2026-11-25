# Stem files (Native Instruments Stems)

Status, 2026-11-25: built. `crates/stems/src/nistem.rs` reads the file's
`stem` box, `crates/app/src/stemfile.rs` decodes the stems into the bank,
and the STEMS controls take three or four stems.

## The format

A stem file is an ordinary MP4 (`.stem.m4a`, or `.stem.mp4` in older
Traktor and store downloads) with five audio tracks:

- **Track 1** is the stereo master. It is the only enabled track, so any
  player plays the mix. The deck decodes it as the track, as before.
- **Tracks 2–5** are the four stems, disabled.
- **`moov/udta/stem`** holds JSON: the stems' names and colours, and
  mastering settings (a compressor and limiter) a player may apply to the
  stems' sum.

All 14 test files (a Traktor library) have four stems named Drums, Bass,
Synths and Vox, in 44.1 kHz stereo AAC. Two encoders wrote them, and every
file has its mastering turned off.

## How the deck plays them

- **Same bank, same controls.** The bank holds three or four stems, each
  with a label (`stems::StemBank::labels`). The mixer, waveforms, the
  CDJ-3000 panel and the XDJ pads take the count from it. MENU → STEMS
  gates stem files like every other source.
- **Lined up by construction.** The stems are decoded in one pass with
  the deck's decoder settings (AAC with no gapless trim) and converted to
  the deck rate by the same converter as the track. Symphonia ignores MP4
  edit lists for every track alike, so the stems sit on the master's
  timeline with no offset to measure.
- **Still checked.** Once decoded, the stems must be as long as the track
  (within 4,096 frames, under 0.1 s) and their sum must match the deck's decode at
  offset 0 (`stems::align_by`: correlation ≥ 0.9 at 25 / 50 / 75 %). If
  not, they are refused and the track plays on.
- **Fills from the top.** The bank is published once it holds stems, so
  the controls work within a moment of a load. Measured on an M-series Mac
  (release build): 0.3–1.5 s for a whole track at 44.1 kHz, 0.8–3.4 s at
  48 kHz, where the four converters do most of the work.
- **Over LINK.** A fetched MP4 keeps a second reader of its bytes
  (`Growing::share`), so its stems come from the download already made.
- **Headroom.** Stems are stored at half level (`SPLIT_SCALE`), as a split
  is, because AAC can decode a little past full scale.

## Masters and their stems

FULL MIX plays the file's master untouched. As soon as a stem is turned
down, the deck crossfades to the stems' sum. How close that sum is to the
master varies by file (`stemfile::tests::real_stem_files`):

| Files | Master vs stem sum | Left after matching the level |
|---|---|---|
| 9 (one encoder) | 0.0 dB | −21 to −25 dB (AAC coding noise) |
| 5 (the other encoder) | master 1.1–2.4 dB louder | −10 to −12 dB |

So on the second group, touching a stem drops the level by 1–2 dB and
loses the master's limiting. That comes from the files: their masters were
mastered apart from their stems. The format's answer is its mastering
settings, which these files turn off and OpenDeck does not apply.

## Four stems from a split

MENU → STEM SPLIT 4 keeps HTDemucs's own drums, bass, other and vocals
instead of folding bass + other into harmonics. Its keys are DRUMS, BASS,
INSTRUMENTS and VOCAL. It applies from the next split, and the memory
check adds one more stem's bank. The stemd server, live stems and the
OverCue format stay three-stem: cdj3k-mods and OverCue play three.
