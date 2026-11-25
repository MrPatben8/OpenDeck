//! The input bus.
//!
//! Every source — keyboard, the touch screen (mouse for now), MIDI, a script,
//! the control surface — produces [`Event`]s.  `DeckApp::apply` is the only
//! place they change state.  Sources own no deck state and never touch the
//! audio atomics directly.  See docs/INPUT_PLAN.md.
//!
//! Deck actions use `opendeck_protocol::ControlEvent`, the same type the MCU
//! adapter and the engine crate speak.  Display-only settings are `UiEvent`.

pub use opendeck_protocol::ControlEvent;

#[derive(Debug, Clone)]
pub enum Event {
    /// Something a physical deck control would do.
    Deck(ControlEvent),
    /// A display setting; never reaches the audio path.
    Ui(UiEvent),
    /// Load this file (a plugin host restoring the deck's track), and with
    /// `play` start it playing once it has loaded.
    Load { path: std::path::PathBuf, play: bool },
    /// Load a track from its bytes (a browser, which has no files: a
    /// fetched or dropped file); `name` gives its title and format (by
    /// extension).
    LoadData { name: String, data: TrackData, play: bool },
    /// The fetch for a `LoadData` failed (a catalogue download): the LOADING
    /// readout it showed comes down and the deck says so.
    LoadFailed { name: String, why: String },
}

/// A whole audio file in memory.
#[derive(Clone)]
pub struct TrackData(pub Vec<u8>);

impl std::fmt::Debug for TrackData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{} bytes", self.0.len()) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiEvent {
    /// Toggle TIME (elapsed) ↔ REMAIN.
    TimeMode,
    /// DECK VIEW: the whole deck around the screen ↔ the screen alone
    /// (desktop; the F key).
    DeckView,
    /// DECK VIEW set rather than flipped: true for the whole deck (the
    /// browser page's CONTROLS button, which keeps its own state).
    SetDeckView(bool),
    /// Toggle AUTO CUE: on load, cue at the first audible sound instead of 0:00.
    AutoCue,
    /// Cycle Waveform Color: RGB → 3 BAND → BLUE.
    CycleColor,
    /// Zoom the enlarged waveform by whole steps; negative = out.
    ZoomStep(i32),
    /// Toggle the ZOOM / GRID ADJUST mode indicator.
    ZoomGridMode,
    /// Phase-meter slot: 4-box beat display ↔ master alignment ticks.
    PhaseMeterView,
    /// Select the source column key: LINK or the local file/USB.
    Source(Source),
    /// A top-row touch key or a screen we do not have yet.
    Screen(Screen),
    /// PERFORM: what the pads do — HOT CUE or BEAT JUMP.
    PerformMode(PerformMode),
    /// PERFORM: BANK — flip the pads between hot cues A–D and E–H.
    PerformBank,
    /// Stems: set one stem's level (0..1), by its key in bank order (0 drums,
    /// 1 vocal, 2 harmonics; or a four-stem track's 0–3).
    StemGain { stem: usize, gain: f32 },
    /// Stems: FULL MIX — every stem back to full (the original plays).
    StemsFullMix,
    /// PERFORM: DELETE –CALL — arm/disarm "the next pad tap deletes that hot cue".
    PerformDelete,
    /// TAG TRACK / REMOVE: in BROWSE, tag/untag the highlighted track; on the
    /// TAG LIST screen, remove the highlighted one.
    TagTrack,
    /// Open (true) or close BROWSE outright, for surfaces that report BROWSE
    /// as a level (a CDJ-3000 over lanhid) rather than a toggling key.
    ShowBrowse(bool),
    /// A CDJ-3000 panel key went down or up, by cdj3k-emu's name for it
    /// (`"PLAY"`, `"HOT_C"`, `"SEARCH_NEXT"`…).  From the deck's own sub-CPU
    /// (`surface::subucom`); `DeckApp` gives it the faceplate's behaviour.
    PanelKey { key: &'static str, pressed: bool },
    /// A touch on the unit's LCD (the sub-CPU's touch panel), as fractions
    /// of the screen from its top-left; `down: false` is the lift.
    PanelTouch { x: f32, y: f32, down: bool },
    /// SEARCH: open it, or edit the text (the CDJ-3000's on-screen keyboard,
    /// or typing on a computer keyboard).
    Search(SearchEdit),
    /// BROWSE on a rekordbox source: open the `n`th category (ARTIST, ALBUM…)
    /// from the CDJ-3000 skin's category column.
    BrowseCategory(usize),
    /// A list row tapped while the category column has the highlight:
    /// back into the list, on that row.
    BrowseRow(usize),
    /// The track table's second-row key.
    BrowseDetail,
    /// The track table's INFO key.
    BrowseInfo,
    /// The track table's PREVIEW tab.
    BrowsePreview,
    /// The table's text-size key.
    BrowseFont,
    /// MENU: a row was tapped — select it and step its value.
    MenuTap(usize),
    /// GRID ADJUST touch keys (shown in place of the Bars readouts while the
    /// "– GRID" half of the ZOOM pill is selected).
    GridAdjust(GridAdjust),
    /// iPhone: flip between the SCREEN and CONTROLS pages.  The two-finger
    /// swipe does the same thing; this is the visible control for it.
    PhonePageFlip,
    /// Step a setting as its MENU row would (the CDJ's QUANTIZE key).
    CycleSetting(crate::settings::Setting),
    /// TRACK SEARCH |◀◀ / ▶▶| (CDJ-3000 faceplate): back to the start of the
    /// track, or load the next track in its folder.
    TrackSearch { next: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridAdjust {
    /// Back to the analysed / rekordbox grid.
    Reset,
    /// SNAP GRID (CUE): the nearest beat moves onto the cue point.
    SnapCue,
    /// SHIFT GRID (CUE): the cue point becomes beat 1.
    ShiftCue,
    /// CDJ-3000 ◀◀ 1/2 / ▶▶ 1/2: slide the grid half a beat.
    HalfBeat { forward: bool },
    /// CDJ-3000 SHIFT GRID: fold SYNC's held phase offset (left by a jog
    /// nudge while synced) into the grid, so the deck stays where it is heard
    /// with no offset.
    ShiftSync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source { Link, Usb }

/// An edit to the SEARCH text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEdit { Open, Char(char), Backspace, Clear }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen { Browse, TagList, Info, Menu, Perform, Source, History, Playlist }

/// PERFORM pad mode: the pads are hot cues, or beat jumps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerformMode { HotCue, BeatJump, Stems }

/// Zoom levels for the enlarged waveform, in waveform columns across the
/// field.  Index 2 is the default the display has always used.
pub const ZOOM_LEVELS: [f32; 6] = [300.0, 450.0, 600.0, 900.0, 1200.0, 1800.0];
pub const ZOOM_DEFAULT: usize = 2;

// The fader's range is the TEMPO RANGE menu setting (`Settings::tempo_range`,
// default ±16 %).

// DJ convention: pushing the tempo fader DOWN speeds up, UP slows down.
// `position` is geometric (0 = bottom of travel, 1 = top), so bottom = fastest.
// `range` is the fader's reach as a fraction (0.16 = ±16 %).
pub fn fader_to_speed(position: f32, range: f32) -> f32 {
    1.0 + (0.5 - position.clamp(0.0, 1.0)) * 2.0 * range
}

pub fn speed_to_fader(speed: f32, range: f32) -> f32 {
    (0.5 - (speed - 1.0) / (2.0 * range)).clamp(0.0, 1.0)
}

/// TEMPO RANGE changed: the fader is a physical part and stays where it is,
/// so the tempo follows the new range (+3 % on ±6 is +8 % on ±16, as on a
/// CDJ).
pub fn speed_after_range_change(speed: f32, old_range: f32, new_range: f32) -> f32 {
    fader_to_speed(speed_to_fader(speed, old_range), new_range)
}

/// Audio time one **canonical** jog tick scrubs the playhead (deck paused, or
/// VINYL while playing); the tempo-nudge law scales off the same tick. Each
/// jog source normalises its device's native resolution to this tick (the
/// MIDI surface via its `scale`, the CDJ HID surface via its ticks/rev), so a
/// single feel serves every controller. Tune this to change scrub feel
/// everywhere at once.
pub const JOG_SECS_PER_TICK: f64 = 0.020;

#[cfg(test)]
mod range_tests {
    use super::*;

    #[test]
    fn a_range_change_keeps_the_fader_where_it_is() {
        // Half way down on ±6 (+3 %) is +8 % on ±16 and +5 % on ±10.
        assert!((speed_after_range_change(1.03, 0.06, 0.16) - 1.08).abs() < 1e-5);
        assert!((speed_after_range_change(1.08, 0.16, 0.10) - 1.05).abs() < 1e-5);
        for (speed, a, b) in [(0.97f32, 0.10, 1.00), (1.06, 0.06, 0.16), (1.0, 0.16, 0.06), (0.9, 0.16, 0.10)] {
            let after = speed_after_range_change(speed, a, b);
            assert!((speed_to_fader(after, b) - speed_to_fader(speed, a)).abs() < 1e-5, "{speed} {a}→{b}");
        }
    }
}
