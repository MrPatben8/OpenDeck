//! Screen chrome — everything drawn with egui on top of the waveform pass,
//! and every touch target on it.
//!
//! Layout is the Pioneer XDJ-1000MK2 normal playback screen.  Region
//! fractions and type sizes were measured from a photograph of the unit
//! (`reference/pioneer/xdj-1000mk2-photo.png`), cross-checked against the
//! manual's part-names diagram (DRI1396B p.16).  The two waveforms are drawn
//! by the shader into the rects this module hands out; everything else is
//! painted here.
//!
//! Touch: egui folds winit touch and mouse into one pointer, so the mouse is
//! the touch panel until there is a real one.  Every target is
//! `ui.interact` on a Layout rect; hits are pushed onto the input bus as
//! [`Event`]s and applied by `DeckApp::apply`.  This module reads a
//! [`DeckSnapshot`] and holds no deck state of its own.

use crate::input::{ControlEvent, Event, Screen as TopScreen, Source, UiEvent};
use crate::browser::Browser;
use crate::taglist::TagList;
use crate::settings::Settings;
use crate::snapshot::{DeckSnapshot, StemsState};
use crate::chrome::{ChromeCache, Lamp, RoundKind, Sprite};
use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};

// ── Palette ───────────────────────────────────────────────────────────────────
// Sampled from the photo: black ground, slate-blue touch keys, a navy title
// bar, white readouts.  Colour carries state only.

const BG:      Color32 = Color32::from_rgb(0x03, 0x04, 0x06);
const BAR:     Color32 = Color32::from_rgb(0x1a, 0x27, 0x3d);   // title bar
const KEY:     Color32 = Color32::from_rgb(0x3a, 0x46, 0x58);   // touch key face
const KEY_LO:  Color32 = Color32::from_rgb(0x2a, 0x33, 0x40);   // key face, dim
const KEY_HI:  Color32 = Color32::from_rgb(0x55, 0x64, 0x7a);   // key face, pressed
const TEXT:    Color32 = Color32::from_rgb(0xf6, 0xf7, 0xf8);
const DIM:     Color32 = Color32::from_rgb(0x9a, 0xa3, 0xae);
const FAINT:   Color32 = Color32::from_rgb(0x4a, 0x52, 0x5c);
const BLUE:    Color32 = Color32::from_rgb(0x2f, 0x7f, 0xe0);
const ORANGE:  Color32 = Color32::from_rgb(0xf0, 0x8a, 0x1e);
const RED:     Color32 = Color32::from_rgb(0xe0, 0x2a, 0x2a);
const GREEN:   Color32 = Color32::from_rgb(0x3c, 0xc8, 0x50);
const GOLD:    Color32 = Color32::from_rgb(0xf0, 0xb0, 0x20);   // MASTER state
// Faceplate (chrome) — the physical deck body around the screen.
pub(crate) const BODY:    Color32 = Color32::from_rgb(0x18, 0x1a, 0x1d);   // letterbox + redaction fill
pub(crate) const FACE_BODY: Color32 = Color32::from_rgb(0x2b, 0x2e, 0x33); // stand-in deck body (no photo)
const PRINT:   Color32 = Color32::from_rgb(0x26, 0x28, 0x2c);   // legend printed on a silver cap

/// Same RGB, custom alpha — a translucent lit overlay to lay over the photo.
fn tint(c: Color32, a: u8) -> Color32 { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a) }

// ── Layout ────────────────────────────────────────────────────────────────────

/// Screen regions in logical points, as fractions of the screen so the same
/// proportions hold on the 7" panel and in a desktop window.
pub struct Layout {
    pub screen:   Rect,
    // left column
    pub logo:     Rect,
    pub link:     Rect,
    pub usb:      Rect,
    pub player:   Rect,
    pub slip:     Rect,
    // top
    pub keys:     Rect,
    pub title:    Rect,
    // middle
    pub phase:    Rect,   // phase meter boxes
    pub bars:     Rect,   // "--.- Bars" readouts
    pub wave:     Rect,   // enlarged waveform (shader)
    pub cueloop:  Rect,   // DELETE / MEMORY
    pub call:     Rect,   // ◀ / ▶
    pub zoom:     Rect,   // ZOOM – GRID pill
    // info row
    pub track:    Rect,
    pub acue:     Rect,
    pub time:     Rect,
    pub tempo:    Rect,
    pub sync:     Rect,
    pub master:   Rect,
    // bottom
    pub overview: Rect,   // playing address (shader)
    pub needle:   Rect,   // NEEDLE SEARCH bar
    pub range:    Rect,   // ±N badge
    pub bpm:      Rect,
}

pub fn layout(screen: Rect) -> Layout {
    let (ox, oy) = (screen.min.x, screen.min.y);
    let w = screen.width();
    let h = screen.height();
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Rect::from_min_max(Pos2::new(ox + x0 * w, oy + y0 * h), Pos2::new(ox + x1 * w, oy + y1 * h))
    };
    let lc = 0.092;   // left column right edge
    let rc = 0.805;   // right column left edge
    Layout {
        screen:   r(0.0, 0.0, 1.0, 1.0),
        logo:     r(0.004, 0.010, lc - 0.004, 0.225),
        link:     r(0.004, 0.240, lc - 0.004, 0.440),
        usb:      r(0.004, 0.452, lc - 0.004, 0.655),
        player:   r(0.004, 0.690, lc - 0.004, 0.830),
        slip:     r(0.004, 0.865, lc - 0.004, 0.985),

        keys:     r(lc + 0.006, 0.010, 0.996, 0.120),
        title:    r(lc + 0.006, 0.130, 0.996, 0.200),

        phase:    r(0.305, 0.232, 0.595, 0.308),
        bars:     r(0.610, 0.232, rc,    0.308),
        wave:     r(0.190, 0.340, 0.785, 0.660),
        cueloop:  r(rc + 0.006, 0.318, 0.996, 0.440),
        call:     r(rc + 0.006, 0.478, 0.996, 0.600),
        zoom:     r(rc + 0.030, 0.622, 0.972, 0.655),

        track:    r(0.125, 0.690, 0.215, 0.830),
        acue:     r(0.230, 0.768, 0.320, 0.808),
        time:     r(0.350, 0.690, 0.600, 0.830),
        tempo:    r(0.630, 0.690, 0.790, 0.830),
        sync:     r(rc + 0.006, 0.692, 0.897, 0.808),
        master:   r(0.903, 0.692, 0.996, 0.808),

        overview: r(0.127, 0.846, 0.776, 0.934),
        needle:   r(0.127, 0.948, 0.776, 0.982),
        range:    r(0.806, 0.853, 0.867, 0.892),
        bpm:      r(0.885, 0.846, 0.996, 0.945),
    }
}

// ── PERFORM screen ────────────────────────────────────────────────────────────

/// PERFORM's sub-layout over the top band (everything above the info row, left
/// of the CUE/LOOP + CALL column), measured off the XDJ-1000MK2 PERFORM photo
/// (reference/photos/xdj-1000mk2-perform.jpg).  The left column becomes the
/// mode pair / DELETE –CALL / BANK, the phase meter moves to the top, the
/// enlarged waveform shrinks to a strip, four pads sit below it, and the
/// BEAT LOOP row below those.
pub struct PerformLayout {
    pub mode_hotcue:   Rect,
    pub mode_beatjump: Rect,
    pub delete_call:   Rect,
    /// STEMS pad mode, under BANK; drawn only with the MENU's STEMS setting on.
    pub mode_stems:    Rect,
    pub bank:          Rect,
    pub phase:         Rect,
    pub bars:          Rect,
    /// Compact enlarged-waveform strip — the shader viewport in PERFORM.
    pub wave:          Rect,
    pub pads:          [Rect; 4],
    /// BEAT LOOP row: 1/2 · 1 · 2 · 4 · 8 · 16 beats, plus its label at left.
    pub beatloop:      [Rect; 6],
    pub beatloop_lbl:  Rect,
    /// The lit PERFORM key, in the tab row's last slot (tap to exit).
    pub perform_key:   Rect,
}

pub fn perform_layout(screen: Rect) -> PerformLayout {
    let (ox, oy) = (screen.min.x, screen.min.y);
    let (w, h) = (screen.width(), screen.height());
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Rect::from_min_max(Pos2::new(ox + x0 * w, oy + y0 * h), Pos2::new(ox + x1 * w, oy + y1 * h))
    };
    let lc = 0.092;
    // Pads: four across, from just left of the waveform to its right edge.
    let (px0, px1, gap) = (0.125, 0.785, 0.010);
    let pw = (px1 - px0 - 3.0 * gap) / 4.0;
    let pad = |i: usize| { let x = px0 + i as f32 * (pw + gap); r(x, 0.333, x + pw, 0.459) };
    // BEAT LOOP row: six across the same span, below the pads.
    let bgap = 0.007;
    let bw = (px1 - px0 - 5.0 * bgap) / 6.0;
    let bl = |i: usize| { let x = px0 + i as f32 * (bw + bgap); r(x, 0.497, x + bw, 0.629) };
    // PERFORM key = the tab row's 5th slot, exactly where draw_keys puts it.
    let keys = r(lc + 0.006, 0.010, 0.996, 0.120);
    let kw = (keys.width() - 2.0 * 4.0) / 5.0;
    let kx = keys.min.x + 4.0 * (kw + 2.0);
    PerformLayout {
        mode_hotcue:   r(0.004, 0.030, lc - 0.004, 0.085),
        mode_beatjump: r(0.004, 0.092, lc - 0.004, 0.147),
        delete_call:   r(0.004, 0.176, lc - 0.004, 0.289),
        bank:          r(0.004, 0.333, lc - 0.004, 0.440),
        mode_stems:    r(0.004, 0.452, lc - 0.004, 0.530),
        phase:         r(0.305, 0.030, 0.595, 0.115),
        bars:          r(0.610, 0.030, 0.805, 0.115),
        wave:          r(0.190, 0.175, 0.785, 0.300),
        pads:          [pad(0), pad(1), pad(2), pad(3)],
        beatloop:      [bl(0), bl(1), bl(2), bl(3), bl(4), bl(5)],
        beatloop_lbl:  r(0.004, 0.540, lc - 0.004, 0.590),
        perform_key:   Rect::from_min_max(Pos2::new(kx, keys.min.y), keys.max),
    }
}

// ── Faceplate (chrome) ────────────────────────────────────────────────────────
//
// The full physical XDJ-1000MK2 deck rendered around the screen, enabled with
// `--faceplate` (default is screen-only, what the Pi/hardware target wants).
// FIRST PASS: proportions are approximate and want tuning against the real unit;
// all region fractions live in `faceplate_layout` so they are easy to nudge.
// Every control emits the same `ControlEvent`s a physical control would, so this
// doubles as the touch adapter and as the dimensioned mockup for the panel.

/// Faceplate regions, placed as fractions of `base` (the photo's drawn rect, or
/// the whole window when there is no photo).  Fractions measured from the
/// XDJ-1000MK2 photo — tune here.  SYNC/MASTER are on the SCREEN (touch), not
/// physical, so they are not chrome.
pub struct FaceLayout {
    /// The deck body's drawn rect (letterboxed to `FACE_ASPECT` in landscape,
    /// the whole window in portrait).
    pub base:     Rect,
    pub jog:      Rect,
    pub fader:    Rect,
    pub play:     Rect,
    pub cue:      Rect,
    /// Loop IN/OUT: present on the landscape faceplate (cropped from the photo),
    /// but None in portrait/iOS until loop support lands — nothing to trigger yet.
    pub loop_in:  Option<Rect>,
    pub loop_out: Option<Rect>,
    /// RELOOP/EXIT: on the landscape photo, but None in portrait/iOS — it needs
    /// the loop engine (unbuilt in the app), same as loop_in/loop_out.
    pub reloop:   Option<Rect>,
    /// BROWSE rotary: None on the phone's controls page (it lives beside the
    /// LCD on the screen page instead).
    pub browse:   Option<Rect>,
    pub mt:       Rect,   // MASTER TEMPO (key lock)
    /// Portrait-only physical buttons left of the screen (None in landscape,
    /// where TIME/AUTO CUE live inside the LCD as on the real XDJ faceplate).
    pub time_mode: Option<Rect>,
    pub auto_cue:  Option<Rect>,
    /// TAG TRACK / REMOVE (portrait): beside the browse knob, as on the unit.
    pub tag_track: Option<Rect>,
    /// BACK: up one level in BROWSE, or leave TAG LIST / MENU.  Beside TAG
    /// TRACK on the unit (the two buttons above the browse knob).
    pub back:      Option<Rect>,
    /// JOG MODE (VINYL) button — lit while in vinyl mode.
    pub jog_mode:  Option<Rect>,
    /// Printed captions above their controls (the CDJ-3000 panel) rather
    /// than under them (the XDJ's).
    pub captions_above: bool,
    /// Printed-caption text size (points): the layouts pack differently.
    pub caption:   f32,
}

/// Proportions of the deck photo the `faceplate_layout` fractions were measured
/// against.  Used to place the faceplate when no photo is available, so the
/// control fractions still land where they should.
pub const FACE_ASPECT: Vec2 = Vec2::new(860.0, 1090.0);

fn face_rect(base: Rect, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    let (w, h) = (base.width(), base.height());
    Rect::from_min_max(base.min + Vec2::new(x0 * w, y0 * h), base.min + Vec2::new(x1 * w, y1 * h))
}

/// Lay out the deck within `base` (the photo's drawn rect). (screen_rect, chrome).
pub fn faceplate_layout(base: Rect) -> (Rect, FaceLayout) {
    let w = base.width();
    let disk = |cx: f32, cy: f32, rw: f32|
        Rect::from_center_size(base.min + Vec2::new(cx * w, cy * base.height()), Vec2::splat(2.0 * rw * w));

    // Coordinates measured off a labelled grid over the photo (2026-08-27).
    let screen = face_rect(base, 0.250, 0.075, 0.735, 0.290);   // the display panel
    let face = FaceLayout {
        base,
        jog:      disk(0.500, 0.645, 0.340),
        fader:    face_rect(base, 0.895, 0.615, 0.930, 0.940),
        play:     disk(0.070, 0.887, 0.057),
        cue:      disk(0.077, 0.771, 0.057),
        loop_in:  Some(face_rect(base, 0.040, 0.345, 0.110, 0.390)),
        loop_out: Some(face_rect(base, 0.125, 0.345, 0.185, 0.390)),
        reloop:   Some(disk(0.255, 0.370, 0.025)),
        browse:   Some(disk(0.845, 0.205, 0.065)),
        mt:       disk(0.925, 0.565, 0.018),
        time_mode: None,
        auto_cue:  None,
        // The two rectangular buttons above the browse knob on the photo:
        // BACK (left) and TAG TRACK / REMOVE (right).
        back:      Some(face_rect(base, 0.797, 0.094, 0.841, 0.126)),
        tag_track: Some(face_rect(base, 0.843, 0.094, 0.888, 0.126)),
        // The rectangular VINYL button right of the jog, under VINYL SPEED ADJUST.
        jog_mode:  Some(face_rect(base, 0.903, 0.427, 0.948, 0.450)),
        captions_above: false,
        caption:   w * 0.011,
    };
    (screen, face)
}

/// iPad 13" portrait pixel size — the aspect the portrait dev window and the
/// on-device layout are proportioned to.
pub const PORTRAIT_ASPECT: Vec2 = Vec2::new(2064.0, 2752.0);

/// Portrait chrome for the iPad (`OPENDECK_PORTRAIT=1`): the LCD spans most of
/// the top, the BROWSE rotary sits top-right, and TIME/AUTO CUE stack in a left
/// column beside the screen (as physical buttons on a real XDJ).  Big jog wheel
/// centred below, tempo fader down the right, transport along the bottom.
/// Fractions of `base` (the portrait window rect); tune here against screenshots.
pub fn portrait_layout(base: Rect) -> (Rect, FaceLayout) {
    let w = base.width();
    let disk = |cx: f32, cy: f32, rw: f32|
        Rect::from_center_size(base.min + Vec2::new(cx * w, cy * base.height()), Vec2::splat(2.0 * rw * w));

    // LCD: the real XDJ-1000MK2 display is 800x480 (5:3) and 6" wide.  Size it to
    // 6" (the minimum asked for), keep the 5:3 aspect EXACTLY, and centre it
    // horizontally at the top.  A 13" iPad in portrait is ~7.82" wide (2064 px
    // @264 ppi), so 6" is ~0.767 of the window width.  Deriving the height from
    // the true base w/h ratio keeps the LCD 5:3 regardless of the window.
    const SCREEN_ASPECT: f32 = 800.0 / 480.0;   // 5:3
    const IPAD_W_IN:     f32 = 7.75;            // 13" iPad portrait width, inches (measured)
    let sw  = (6.0 / IPAD_W_IN).min(0.98);                          // 6" of the width
    let sh  = sw * (base.width() / base.height()) / SCREEN_ASPECT;  // 5:3 in pixels
    let sx0 = (1.0 - sw) / 2.0;                                     // centred
    let sy0 = 0.030;
    let screen = face_rect(base, sx0, sy0, sx0 + sw, sy0 + sh);

    // LOOP IN / OUT: rectangular domed buttons, sized from a height at the
    // sprite's own aspect.
    let loop_btn = |cx: f32, cy: f32| {
        let hpx = 0.040 * base.height();
        Rect::from_center_size(base.min + Vec2::new(cx * w, cy * base.height()),
                               Vec2::new(hpx * crate::chrome::LOOP_ASPECT, hpx))
    };
    let face = FaceLayout {
        base,
        // Jog dropped from 0.610 → 0.650 so its top clears the LCD's lower edge
        // (they were kissing at the old centre); removing LOOP IN/OUT below frees
        // the room for it.
        jog:      disk(0.500, 0.650, 0.300),
        fader:    face_rect(base, 0.886, 0.462, 0.950, 0.818),
        // CUE above PLAY/PAUSE, stacked vertically at the bottom-left, as on the
        // real XDJ (CUE upper, PLAY the bottom-left corner button).
        cue:      disk(0.115, 0.775, 0.060),
        play:     disk(0.115, 0.905, 0.060),
        // LOOP IN / OUT and RELOOP/EXIT: back now the loop engine exists.  Sat
        // in the strip under the jog (its edge is ~0.875), left of the fader.
        loop_in:  Some(loop_btn(0.5625, 0.920)),
        loop_out: Some(loop_btn(0.6675, 0.920)),
        reloop:   Some(disk(0.775, 0.920, 0.026)),
        // Browse knob in the right margin beside the screen; TIME/AUTO CUE stacked
        // in the left margin.  (Margins are (1-sw)/2 ≈ 0.117 wide at 6".)
        browse:   Some(disk(0.945, 0.105, 0.048)),
        // MASTER TEMPO: centred above the tempo fader (x = the fader's centre),
        // in the gap between the LCD's lower edge (~0.37) and the fader top.
        mt:       disk(0.918, 0.400, 0.020),
        time_mode: Some(face_rect(base, 0.012, 0.055, 0.104, 0.120)),
        auto_cue:  Some(face_rect(base, 0.012, 0.150, 0.104, 0.215)),
        // Under the BROWSE knob's caption, right of the LCD (which ends ~0.887):
        // TAG TRACK then BACK, stacked (the margin is too narrow for the unit's
        // side-by-side pair).
        tag_track: Some(face_rect(base, 0.892, 0.192, 0.996, 0.238)),
        back:      Some(face_rect(base, 0.892, 0.252, 0.996, 0.298)),
        // JOG MODE under the tempo fader (which ends ~0.818), bottom-right.
        jog_mode:  Some(face_rect(base, 0.884, 0.880, 0.952, 0.920)),
        captions_above: false,
        caption:   w * 0.018,
    };
    (screen, face)
}

// ── Phone (iPhone, landscape) ─────────────────────────────────────────────────
//
// A phone has no room for the LCD and the deck side by side, so it gets two
// pages the DJ flips between with a two-finger swipe (up = controls, down =
// screen; see `DeckApp::phone_swipe`):
//
// - SCREEN: the XDJ LCD at full height (5:3), with a slim column beside it
//   holding the controls you need while looking at the screen — BROWSE knob,
//   TAG TRACK, BACK, CUE, PLAY.
// - CONTROLS: the jog, tempo fader, transport, loops, MASTER TEMPO and JOG
//   MODE, with the phase meter and the BPM / TEMPO readouts across the top so
//   nudges and tempo moves can be watched without flipping back.
//
// Everything else stays on the LCD.  A translucent overlay was considered and
// rejected as visually confusing (#43).

// Desktop preview (`OPENDECK_PHONE=1`) opens a 932×430 pt window, an iPhone
// 6.9" in landscape; the screenshot harness uses OPENDECK_WINDOW=2868x1320.

/// Safe-area insets of a landscape iPhone with a Dynamic Island, in points:
/// (left, top, right, bottom).  The desktop preview's stand-in; on the device
/// the real insets come from winit (`phone_insets` in lib.rs).
pub const PHONE_INSETS: (f32, f32, f32, f32) = (59.0, 0.0, 59.0, 21.0);

/// Safe-area insets as `PHONE_INSETS`: (left, top, right, bottom) in points.
pub type Insets = (f32, f32, f32, f32);

fn inset(win: Rect, ins: Insets) -> Rect {
    let (l, t, r, b) = ins;
    Rect::from_min_max(Pos2::new(win.min.x + l, win.min.y + t), Pos2::new(win.max.x - r, win.max.y - b))
}

/// The screen page's side column.
pub struct PhoneSide {
    pub browse:    Rect,
    pub tag_track: Rect,
    pub back:      Rect,
    pub cue:       Rect,
    pub play:      Rect,
    pub caption:   f32,
    /// Bottom safe-area band (home indicator), where the page-flip pill sits.
    pub bottom:    f32,
}

/// The controls page's readout strip across the top.
pub struct PhoneStrip {
    pub meter: Rect,
    pub tempo: Rect,
    pub bpm:   Rect,
    /// Bottom safe-area band (home indicator), where the page-flip pill sits.
    pub bottom: f32,
}

/// The phone's two pages.
pub enum PhoneLayout {
    Screen(PhoneSide),
    Controls(FaceLayout, PhoneStrip),
}

/// SCREEN page: (lcd rect, side column).
pub fn phone_screen_layout(win: Rect, ins: Insets) -> (Rect, PhoneSide) {
    let base = inset(win, ins);
    let h = base.height();
    let lcd_w = (h * 800.0 / 480.0).min(base.width() - 110.0);
    let lcd = Rect::from_min_size(base.min, Vec2::new(lcd_w, h));
    let col = Rect::from_min_max(Pos2::new(lcd.max.x + 6.0, base.min.y), base.max);
    let cx = col.center().x;
    let disk = |cy: f32, d: f32| Rect::from_center_size(Pos2::new(cx, base.min.y + cy * h), Vec2::splat(d));
    let slab = |cy: f32| Rect::from_center_size(Pos2::new(cx, base.min.y + cy * h), Vec2::new(col.width() - 12.0, (h * 0.10).min(44.0)));
    let knob = (col.width() * 0.66).min(h * 0.22);
    let btn  = (col.width() * 0.50).min(h * 0.16);
    (lcd, PhoneSide {
        browse:    disk(0.13, knob),
        tag_track: slab(0.36),
        back:      slab(0.49),
        cue:       disk(0.66, btn),
        play:      disk(0.86, btn),
        caption:   (h * 0.026).min(11.0),
        bottom:    ins.3,
    })
}

/// CONTROLS page: the faceplate table (no LCD, no browse knob) plus the
/// readout strip.  Fractions of the inset window.
pub fn phone_controls_layout(win: Rect, ins: Insets) -> (FaceLayout, PhoneStrip) {
    let base = inset(win, ins);
    let (w, h) = (base.width(), base.height());
    let disk = |cx: f32, cy: f32, rw: f32|
        Rect::from_center_size(base.min + Vec2::new(cx * w, cy * h), Vec2::splat(2.0 * rw * w));
    let loop_btn = |cx: f32, cy: f32| {
        let hpx = 0.075 * h;
        Rect::from_center_size(base.min + Vec2::new(cx * w, cy * h), Vec2::new(hpx * crate::chrome::LOOP_ASPECT, hpx))
    };
    let face = FaceLayout {
        base,
        // Jog fills the height under the strip; its top clears the strip's
        // lower edge (0.16) and its bottom sits just above the home indicator.
        jog:      disk(0.500, 0.590, 0.185),
        // Fader starts below the MASTER TEMPO lamp's caption.
        fader:    face_rect(base, 0.905, 0.330, 0.945, 0.910),
        cue:      disk(0.085, 0.420, 0.040),
        play:     disk(0.085, 0.730, 0.040),
        loop_in:  Some(loop_btn(0.225, 0.330)),
        loop_out: Some(loop_btn(0.225, 0.530)),
        reloop:   Some(disk(0.225, 0.730, 0.024)),
        browse:   None,
        mt:       disk(0.925, 0.200, 0.018),
        time_mode: None, auto_cue: None, tag_track: None, back: None,
        // JOG MODE: bottom right, between the jog's edge and the fader.
        jog_mode:  Some(face_rect(base, 0.745, 0.800, 0.840, 0.900)),
        captions_above: false,
        caption:   w * 0.012,
    };
    let strip = PhoneStrip {
        meter: face_rect(base, 0.220, 0.020, 0.600, 0.140),
        tempo: face_rect(base, 0.640, 0.010, 0.825, 0.150),
        bpm:   face_rect(base, 0.840, 0.010, 0.985, 0.150),
        bottom: ins.3,
    };
    (face, strip)
}


// ── Second-finger transport ──────────────────────────────────────────────────
// egui-winit turns only the FIRST finger into the pointer; every later finger
// arrives as a bare `Event::Touch`.  So while one finger holds CUE (preview)
// or the platter (vinyl), a second finger on PLAY or CUE reached no widget and
// nothing happened — and "hold CUE, hit PLAY to lock playback in" is the deck
// move that needs exactly that.  This mirrors egui-winit's primary-finger
// rule (first Start becomes the pointer until it Ends) and reports the other
// fingers landing in / lifting from the given rects.

/// A tap whose press AND release land in one frame.  egui never calls that a
/// drag (interaction.rs: "a press-release in the same frame is NOT considered
/// a drag"), so a drag-only momentary control would lose the tap entirely.
/// Callers treat it as a press followed by a release.
pub(crate) fn same_frame_tap(ui: &Ui, r: Rect) -> bool {
    // Read the raw events: `press_origin` is already cleared by the release.
    ui.input(|i| {
        let (mut down_in, mut up) = (false, false);
        for ev in &i.events {
            if let egui::Event::PointerButton { pos, pressed, .. } = ev {
                if *pressed { down_in = r.contains(*pos); } else if down_in { up = true; }
            }
        }
        down_in && up
    })
}

/// What secondary fingers did to one rect this frame.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct SecondTouch {
    /// A second finger landed in the rect this frame, and the rect was set
    /// to act on the press (`act_on_press`).  That finger is then spent: its
    /// lift never reports `tapped`, so "hold CUE, hold PLAY, release CUE,
    /// release PLAY" latches once instead of latching and then pausing.
    pub pressed:  bool,
    /// A second finger that landed in the rect lifted this frame.
    pub released: bool,
    /// `released` with the finger having stayed put — a tap — for a rect that
    /// was NOT set to act on the press when the finger landed.  PLAY uses
    /// this when no other finger is holding a control, so the second finger
    /// of a page swipe that happens to land on PLAY does not toggle the
    /// transport.
    pub tapped:   bool,
    /// A second finger is down in the rect (for the lit state).
    pub down:     bool,
}

#[derive(Clone, Default)]
struct TouchTrack {
    primary: Option<u64>,
    /// (touch id, rect index, start position, distance moved, acted on press)
    held:    Vec<(u64, usize, Pos2, f32, bool)>,
}

/// Fingers beyond the first that land in / lift from the given rects this
/// frame.  Each rect says whether it acts on the press (`true`: `pressed`
/// fires and the finger's lift is only `released`) or on a still tap
/// (`false`: the lift reports `tapped`; movement under `TAP_PT` points still
/// counts).  The choice is latched per finger at the moment it lands.
pub fn second_touches(ui: &Ui, rects: &[(Rect, bool)]) -> Vec<SecondTouch> {
    second_touches_in(ui, "second-touches", rects)
}

/// [`second_touches`] with its own finger tracker, for a second set of
/// rects in the same frame (each tracker must see each event once).
pub fn second_touches_in(ui: &Ui, tracker: &str, rects: &[(Rect, bool)]) -> Vec<SecondTouch> {
    use egui::{Event as E, TouchPhase as P};
    const TAP_PT: f32 = 12.0;
    let key = Id::new(("second-touches", tracker));
    let mut st: TouchTrack = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut out = vec![SecondTouch::default(); rects.len()];
    ui.input(|i| for ev in &i.events {
        let E::Touch { id, phase, pos, .. } = ev else { continue };
        let tid = id.0;
        match phase {
            P::Start => {
                if st.primary.is_none() {
                    st.primary = Some(tid);           // egui-winit's pointer finger
                } else if let Some(k) = rects.iter().position(|(r, _)| r.contains(*pos)) {
                    let act_on_press = rects[k].1;
                    st.held.push((tid, k, *pos, 0.0, act_on_press));
                    out[k].pressed = act_on_press;
                }
            }
            P::Move => {
                if let Some(h) = st.held.iter_mut().find(|h| h.0 == tid) {
                    h.3 = h.3.max(h.2.distance(*pos));
                }
            }
            P::End | P::Cancel => {
                if st.primary == Some(tid) { st.primary = None; }
                if let Some(p) = st.held.iter().position(|h| h.0 == tid) {
                    let (_, k, _, moved, acted) = st.held.remove(p);
                    out[k].released = true;
                    out[k].tapped   = !acted && *phase == P::End && moved < TAP_PT && rects[k].0.contains(*pos);
                }
            }
        }
    });
    for h in &st.held { out[h.1].down = true; }
    ui.data_mut(|d| d.insert_temp(key, st));
    out
}

/// The screen page's side column: BROWSE knob, TAG TRACK, BACK, CUE, PLAY.
fn draw_phone_side(ui: &Ui, ctx: &egui::Context, snap: &DeckSnapshot, sd: &PhoneSide, sel_tagged: bool,
                   chrome: &mut ChromeCache, out: &mut Vec<Event>) {
    let p = ui.painter();
    let lbl = sd.caption;
    let play_resp = ui.interact(sd.play, Id::new("fp-play"), Sense::drag());    // drag-only: PLAY acts on the press, not the lift
    let cue_resp  = ui.interact(sd.cue,  Id::new("fp-cue"),  Sense::drag());   // drag-only: press/release fire at once, even for a still finger
    // A second finger on PLAY acts on its press while the first finger holds
    // CUE (a deliberate deck gesture), else on a still tap's lift (so a page
    // swipe's second finger landing on PLAY cannot toggle the transport).
    // Decided when the finger lands, so releasing CUE first does not turn the
    // PLAY finger's lift into a second, pausing tap.  CUE is momentary.
    let holding = cue_resp.is_pointer_button_down_on();
    let sec = second_touches(ui, &[(sd.play, holding), (sd.cue, true)]);
    let (play2, cue2) = (sec[0], sec[1]);
    let play_lamp = if snap.playing { Some(Lamp::Green) }
                    else if play_resp.is_pointer_button_down_on() || play2.down { Some(Lamp::White) }
                    else { None };
    let cue_lit = cue_resp.is_pointer_button_down_on() || cue2.down;
    {
        let mut sprite = |what: Sprite, r: Rect| crate::chrome::paint(p, ctx, chrome, what, r);
        sprite(Sprite::Round(RoundKind::Knob, None), sd.browse);
        sprite(Sprite::Round(RoundKind::Silver, play_lamp), sd.play);
        sprite(Sprite::Round(RoundKind::Silver, cue_lit.then_some(Lamp::Orange)), sd.cue);
    }
    play_pause_glyph(p, sd.play.center(), sd.play.width() * 0.19, play_lamp.map_or(PRINT, lamp_col));
    text(ui, sd.cue.center(), Align2::CENTER_CENTER, "CUE", sd.cue.width() * 0.30, if cue_lit { ORANGE } else { PRINT });
    let cap = |r: Rect, s: &str| text(ui, Pos2::new(r.center().x, r.max.y + lbl * 0.4), Align2::CENTER_TOP, s, lbl, DIM);
    cap(sd.browse, "BROWSE");   // CUE / PLAY carry their own glyphs; no room for captions
    for (r, label, name, lit) in [(sd.tag_track, "TAG TRACK", "fp-tag", sel_tagged), (sd.back, "BACK", "fp-back", false)] {
        p.rect_filled(r, 3.0, KEY_LO);
        p.rect_stroke(r, 3.0, Stroke::new(1.0_f32, FAINT));
        let resp = ui.interact(r, Id::new(name), Sense::click());
        if lit { p.rect_filled(r, 3.0, tint(BLUE, 120)); }
        else if resp.is_pointer_button_down_on() { p.rect_filled(r, 3.0, tint(TEXT, 70)); }
        text(ui, r.center(), Align2::CENTER_CENTER, label, lbl * 0.95, DIM);
        if resp.clicked() { out.push(if name == "fp-tag" { Event::Ui(UiEvent::TagTrack) } else { Event::Deck(ControlEvent::Back) }); }
    }
    // PLAY acts on the PRESS (a deck starts on the downstroke, and a lock-in
    // must land before the CUE finger lifts); the second-finger cases were
    // decided above.
    if play_resp.drag_started() || same_frame_tap(ui, sd.play) || play2.pressed || play2.tapped { out.push(Event::Deck(ControlEvent::PlayPause)); }
    // CUE is momentary.  With Sense::click_and_drag egui only reported a drag
    // after the pointer moved and a still finger became a *click on release*,
    // so a steady hold sent PRESS on lift and never a RELEASE: the preview
    // started as the finger came off and ran on.  Sense::drag marks the widget
    // dragged the moment it is pressed, so drag_started/stopped are press/release.
    if cue_resp.drag_started() || cue2.pressed  || same_frame_tap(ui, sd.cue) { out.push(Event::Deck(ControlEvent::Cue { pressed: true })); }
    if cue_resp.drag_stopped() || cue2.released || same_frame_tap(ui, sd.cue) { out.push(Event::Deck(ControlEvent::Cue { pressed: false })); }
    browse_knob(ui, sd.browse, out);
}

/// The controls page's readout strip: phase meter, TEMPO %, BPM — the LCD's
/// own readouts, restated so a nudge or a fader move can be watched here.
fn draw_phone_strip(ui: &Ui, snap: &DeckSnapshot, st: &PhoneStrip, out: &mut Vec<Event>) {
    let p = ui.painter();
    // Sizes are relative to a nominal LCD height so the readouts match the
    // screen page's proportions.
    let h = st.meter.height() / 0.076;
    p.rect_filled(st.meter, 0.0, BG);
    let (toggle, _) = tap(ui, st.meter, "phase-meter");
    if toggle { out.push(Event::Ui(UiEvent::PhaseMeterView)); }
    if snap.phase_ticks_view { draw_phase_ticks(ui, snap, st.meter, h); } else { draw_phase_boxes(ui, snap, st.meter, h); }

    // TEMPO: caption top-left, the percentage sized to the box's height with
    // the MT pill beside the caption (tap toggles master tempo, as on the LCD).
    let te = st.tempo;
    p.rect_filled(te, 2.0, BG);
    let cap = te.height() * 0.26;
    text(ui, Pos2::new(te.min.x + h * 0.010, te.min.y + h * 0.004), Align2::LEFT_TOP, "TEMPO", cap, TEXT);
    let mt = Rect::from_min_size(Pos2::new(te.min.x + h * 0.010 + cap * 3.6, te.min.y + h * 0.004), Vec2::new(cap * 1.7, cap * 1.1));
    let (mt_tap, _) = tap(ui, mt, "phone-mt");
    if mt_tap { out.push(Event::Deck(ControlEvent::KeyLockToggle)); }
    if snap.key_lock { p.rect_filled(mt, 2.0, RED); text(ui, mt.center(), Align2::CENTER_CENTER, "MT", cap * 0.8, TEXT); }
    else { p.rect_stroke(mt, 2.0, Stroke::new(1.0_f32, FAINT)); text(ui, mt.center(), Align2::CENTER_CENTER, "MT", cap * 0.8, FAINT); }
    let v = snap.tempo_percent();
    let s = if v.abs() < 0.005 { "0.00".to_string() } else { format!("{:+.2}", v) };
    let big = te.height() * 0.58;
    text(ui, Pos2::new(te.max.x - big * 0.55, te.max.y - h * 0.008), Align2::RIGHT_BOTTOM, s, big, TEXT);
    text(ui, Pos2::new(te.max.x - h * 0.006, te.max.y - h * 0.012), Align2::RIGHT_BOTTOM, "%", big * 0.45, TEXT);

    let b = st.bpm;
    p.rect_filled(b, 2.0, if snap.master { GOLD } else { KEY_LO });
    let ink = if snap.master { Color32::BLACK } else { TEXT };
    let (txt, col) = match (snap.bpm(), snap.beat_grid) {
        (Some(v), Some(g)) => (format!("{:.1}", v), if snap.master { Color32::BLACK } else if g.confidence >= 0.7 { TEXT } else { ORANGE }),
        _ => ("---.-".into(), DIM),
    };
    let dot = txt.find('.').unwrap_or(txt.len());
    let (ip, fp) = txt.split_at(dot);
    let base = b.max.y - h * 0.030;
    let ip_size = h * 0.060;
    text(ui, Pos2::new(b.min.x + h * 0.012, base), Align2::LEFT_BOTTOM, ip, ip_size, col);
    text(ui, Pos2::new(b.min.x + h * 0.012 + ip.len() as f32 * ip_size * 0.56, base), Align2::LEFT_BOTTOM, fp, h * 0.040, col);
    text(ui, Pos2::new(b.max.x - h * 0.010, b.max.y - h * 0.008), Align2::RIGHT_BOTTOM, if snap.master { "MASTER" } else { "BPM" }, h * 0.018, ink);
}

/// Page flip control in the home-indicator margin: the two page dots plus the
/// name of the page a tap goes to.  The two-finger swipe does the same thing,
/// but a swipe is invisible and its axis follows the *app's* landscape frame,
/// which is 90 degrees from the screen when the phone is held portrait — so the
/// gesture alone is not discoverable.  This is the visible way.
///
/// The band is only the bottom safe-area inset tall (the home-indicator strip,
/// 21 pt on a landscape iPhone), but it is the full width of the window and
/// holds no other content, so the target is wide instead of tall.
fn draw_phone_pager(ui: &Ui, win: Rect, controls: bool, bottom: f32, out: &mut Vec<Event>) {
    let band_h = bottom.max(16.0);
    let y      = win.max.y - band_h * 0.5;
    let pill   = Rect::from_center_size(
        Pos2::new(win.center().x, y),
        Vec2::new(152.0_f32.min(win.width() - 16.0), (band_h - 2.0).max(14.0)),
    );

    let resp = ui.interact(pill, Id::new("phone-pager"), Sense::click());
    if resp.clicked() { out.push(Event::Ui(UiEvent::PhonePageFlip)); }

    let p = ui.painter();
    p.rect_filled(pill, pill.height() * 0.5, if resp.is_pointer_button_down_on() { KEY_HI } else { KEY_LO });
    p.rect_stroke(pill, pill.height() * 0.5, Stroke::new(1.0_f32, FAINT));

    // Dots sit left inside the pill; the caption names the page a tap goes to.
    let dot_x = pill.min.x + 14.0;
    for (i, on) in [(0, !controls), (1, controls)] {
        p.circle_filled(Pos2::new(dot_x + i as f32 * 9.0, y), 2.5, if on { TEXT } else { FAINT });
    }
    let label = if controls { "SCREEN" } else { "CONTROLS" };
    text(ui, Pos2::new(dot_x + 20.0, y), Align2::LEFT_CENTER, label, (band_h * 0.52).min(11.0), DIM);
}

/// A round touch target with a translucent lit/press overlay — the photo IS the
/// button, so we only tint it.
fn round_btn(ui: &Ui, r: Rect, name: &str, lit: Option<Color32>, out: &mut Vec<Event>, ev: ControlEvent) {
    let resp = ui.interact(r, Id::new(name), Sense::click());
    if let Some(col) = lit { ui.painter().circle_filled(r.center(), r.width() * 0.5, tint(col, 120)); }
    else if resp.is_pointer_button_down_on() { ui.painter().circle_filled(r.center(), r.width() * 0.5, tint(TEXT, 70)); }
    if resp.clicked() { out.push(Event::Deck(ev)); }
}

/// Screen colour of a button lamp.
fn lamp_col(l: Lamp) -> Color32 {
    match l { Lamp::Green => GREEN, Lamp::Orange => ORANGE, Lamp::White => TEXT }
}

/// Play/pause symbol (triangle + two bars) in `col`, so the button-face graphic
/// lights up.  `s` is the glyph half-height.
fn play_pause_glyph(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let tx = c.x - s * 1.18;
    p.add(egui::Shape::convex_polygon(
        vec![Pos2::new(tx, c.y - s), Pos2::new(tx, c.y + s), Pos2::new(tx + s * 1.1, c.y)],
        col, Stroke::NONE));
    let bw = s * 0.42;
    let gap = s * 0.34;
    let bx = c.x + s * 0.28;
    p.rect_filled(Rect::from_min_size(Pos2::new(bx, c.y - s), Vec2::new(bw, 2.0 * s)), 0.0, col);
    p.rect_filled(Rect::from_min_size(Pos2::new(bx + bw + gap, c.y - s), Vec2::new(bw, 2.0 * s)), 0.0, col);
}

/// Synthetic tempo-fader slot: a recessed dark channel with a centred travel
/// groove.  Portrait draws this instead of cropping the photo (whose crop
/// dragged in the printed pitch scale and sat off-centre).
fn fader_slot(p: &egui::Painter, ft: Rect) {
    let round = ft.width() * 0.22;
    p.rect_filled(ft, round, Color32::from_rgb(0x0a, 0x0b, 0x0d));
    p.rect_stroke(ft, round, Stroke::new(1.5_f32, Color32::from_rgb(0x2c, 0x2e, 0x33)));
    // Centre travel groove.
    let cx = ft.center().x;
    let inset = ft.width() * 0.22;
    p.line_segment(
        [Pos2::new(cx, ft.min.y + inset), Pos2::new(cx, ft.max.y - inset)],
        Stroke::new(ft.width() * 0.07, Color32::from_rgb(0x17, 0x19, 0x1d)),
    );
}

/// Silver fader knob centred at `hy` (shaded sprite), with the printed white
/// centre indicator line in its groove.
fn fader_knob(p: &egui::Painter, ctx: &egui::Context, chrome: &mut ChromeCache, ft: Rect, hy: f32) {
    let kw = ft.width() * 1.9;
    let kh = kw / crate::chrome::KNOB_ASPECT;
    let kr = Rect::from_center_size(Pos2::new(ft.center().x, hy), Vec2::new(kw, kh));
    crate::chrome::paint(p, ctx, chrome, Sprite::FaderKnob, kr);
    p.rect_filled(
        Rect::from_center_size(kr.center(), Vec2::new(kw * 0.80, kh * 0.08)),
        0.0, Color32::from_rgb(0xf2, 0xf4, 0xf6),
    );
}

/// Jog units sent per radian of platter turn: a revolution moves the track
/// 1.8 s (a record at 33⅓ rpm, which is also how fast the centre display's
/// marker turns), at `JOG_SECS_PER_TICK` seconds a unit.
const JOG_UNITS_PER_RAD: f32 = (60.0 / (100.0 / 3.0) / std::f64::consts::TAU / crate::input::JOG_SECS_PER_TICK) as f32;

/// The platter turn (radians, clockwise on screen positive) between two
/// finger positions about `center`, or None near the middle (inside 12 % of
/// `radius`), where the angle swings wildly for a tiny movement.
pub(crate) fn jog_turn(center: Pos2, radius: f32, prev: Pos2, cur: Pos2) -> Option<f32> {
    let (a, b) = (prev - center, cur - center);
    if a.length().min(b.length()) < radius * 0.12 { return None; }
    let mut d = b.angle() - a.angle();
    if d > std::f32::consts::PI { d -= std::f32::consts::TAU; }
    if d < -std::f32::consts::PI { d += std::f32::consts::TAU; }
    Some(d)
}

/// Where the tempo fader takes touches: the slot, widened to the handle and
/// lengthened by half the handle at each end, where it overhangs.
/// Trimmed at any control in `avoid` it would reach above or below the slot.
pub(crate) fn fader_touch(ft: Rect, avoid: &[Rect]) -> Rect {
    let kh = ft.width() * 1.9 / crate::chrome::KNOB_ASPECT;
    let mut t = ft.expand2(Vec2::new(ft.width() * 0.45, kh * 0.5));
    for r in avoid {
        if !t.intersects(*r) { continue; }
        if r.center().y < ft.min.y { t.min.y = t.min.y.max(r.max.y); }
        else if r.center().y > ft.max.y { t.max.y = t.max.y.min(r.min.y); }
    }
    t
}

/// The fader position after dragging from `y0` (where the finger took hold,
/// with the fader at `p0`) to `y`, over a travel of `height` points; up is
/// faster. Relative, so it never jumps and reaches both ends.
pub(crate) fn fader_drag(p0: f32, y0: f32, y: f32, height: f32) -> f32 {
    (p0 - (y - y0) / height.max(1.0)).clamp(0.0, 1.0)
}

/// BROWSE rotary touch behaviour: drag up/down steps the list, tap = LOAD.
pub(crate) fn browse_knob(ui: &Ui, r: Rect, out: &mut Vec<Event>) {
    let brr = ui.interact(r, Id::new("fp-browse"), Sense::click_and_drag());
    if brr.dragged() {
        let d = brr.drag_delta().y;
        if d.abs() > 4.0 { out.push(Event::Deck(ControlEvent::BrowseEncoderDelta { delta: if d > 0.0 { 1 } else { -1 } })); }
    }
    if brr.clicked() { out.push(Event::Deck(ControlEvent::Load)); }
}

/// A rectangular touch target, same overlay treatment as `round_btn`.
fn rect_btn(ui: &Ui, r: Rect, name: &str, lit: Option<Color32>, out: &mut Vec<Event>, ev: ControlEvent) {
    let resp = ui.interact(r, Id::new(name), Sense::click());
    if let Some(col) = lit { ui.painter().rect_filled(r, 2.0, tint(col, 120)); }
    else if resp.is_pointer_button_down_on() { ui.painter().rect_filled(r, 2.0, tint(TEXT, 70)); }
    if resp.clicked() { out.push(Event::Deck(ev)); }
}

/// Draw the faceplate: the shaded chrome (jog, buttons, knob — see
/// `chrome.rs`), the live overlays (jog display, fader handle, lit states,
/// printed legends), and the invisible touch targets that emit `ControlEvent`s.
pub(crate) fn draw_faceplate(ui: &Ui, ctx: &egui::Context, snap: &DeckSnapshot, f: &FaceLayout, sel_tagged: bool,
                  chrome: &mut ChromeCache, out: &mut Vec<Event>) {
    let p = ui.painter();
    let lbl = f.caption;

    // Touch state first: the sprites pick their lit / pressed variant from it.
    let play_resp = ui.interact(f.play, Id::new("fp-play"), Sense::drag());    // drag-only: PLAY acts on the press, not the lift
    let cue_resp  = ui.interact(f.cue,  Id::new("fp-cue"),  Sense::drag());   // drag-only: press/release fire at once, even for a still finger
    // Second-finger PLAY: on the press while CUE or the platter is held (the
    // platter is drag-only, so "being dragged" is "a finger is on it"), else
    // on a still tap's lift — see draw_phone_side.  Latched per finger.
    let holding = cue_resp.is_pointer_button_down_on() || ui.ctx().is_being_dragged(Id::new("fp-jog"));
    let sec = second_touches(ui, &[(f.play, holding), (f.cue, true)]);
    let (play2, cue2) = (sec[0], sec[1]);
    let play_lamp = if snap.playing { Some(Lamp::Green) }
                    else if play_resp.is_pointer_button_down_on() || play2.down { Some(Lamp::White) }
                    else { None };
    let cue_lit = cue_resp.is_pointer_button_down_on() || cue2.down;

    // ── Chrome sprites ───────────────────────────────────────────────────────
    {
        // The platter turns with the finger (its angle is kept below).
        let jog_angle: f32 = ctx.data(|d| d.get_temp(Id::new("fp-jog-angle"))).unwrap_or(0.0);
        crate::chrome::paint(p, ctx, chrome, Sprite::JogShadow, f.jog);   // the light is fixed
        crate::chrome::paint_rotated(p, ctx, chrome, Sprite::JogPlatter, f.jog, jog_angle);
        let mut sprite = |what: Sprite, r: Rect| crate::chrome::paint(p, ctx, chrome, what, r);
        sprite(Sprite::Round(RoundKind::Silver, play_lamp), f.play);
        sprite(Sprite::Round(RoundKind::Silver, cue_lit.then_some(Lamp::Orange)), f.cue);
        if let Some(r) = f.browse { sprite(Sprite::Round(RoundKind::Knob, None), r); }
        sprite(Sprite::Round(RoundKind::Lamp, snap.key_lock.then_some(Lamp::Orange)), f.mt);
        if let Some(r) = f.reloop   { sprite(Sprite::Round(RoundKind::Black, None), r); }
        if let Some(r) = f.loop_in  { sprite(Sprite::Square(snap.loop_active), r); }
        if let Some(r) = f.loop_out { sprite(Sprite::Square(snap.loop_active), r); }
    }
    // Button-face legends: printed dark when off, lit in the lamp colour.
    play_pause_glyph(p, f.play.center(), f.play.width() * 0.19, play_lamp.map_or(PRINT, lamp_col));
    text(ui, f.cue.center(), Align2::CENTER_CENTER, "CUE", f.cue.width() * 0.30, if cue_lit { ORANGE } else { PRINT });

    // Flat rectangular keys (no sprite): JOG MODE / VINYL, and the portrait
    // column — TIME, AUTO CUE, TAG TRACK, BACK — labelled inside the slab.
    let slab = |r: Rect| {
        p.rect_filled(r, 3.0, KEY_LO);
        p.rect_stroke(r, 3.0, Stroke::new(1.0_f32, FAINT));
    };
    if let Some(r) = f.jog_mode {
        slab(r);
        if snap.jog_vinyl { p.rect_stroke(r.expand(1.5), 4.0, Stroke::new(2.0_f32, tint(ORANGE, 110))); }
        text(ui, r.center(), Align2::CENTER_CENTER, "VINYL", lbl * 0.85, if snap.jog_vinyl { ORANGE } else { DIM });
    }
    for (rect, s) in [(f.time_mode, "TIME"), (f.auto_cue, "AUTO CUE"), (f.tag_track, "TAG TRACK"), (f.back, "BACK")] {
        if let Some(r) = rect {
            slab(r);
            text(ui, r.center(), Align2::CENTER_CENTER, s, lbl * 0.85, DIM);
        }
    }
    // Printed captions under each control.
    let cap = |r: Rect, s: &str| if f.captions_above {
        text(ui, Pos2::new(r.center().x, r.min.y - lbl * 0.6), Align2::CENTER_BOTTOM, s, lbl, DIM)
    } else {
        text(ui, Pos2::new(r.center().x, r.max.y + lbl), Align2::CENTER_TOP, s, lbl, DIM)
    };
    cap(f.play,   "PLAY/PAUSE");
    cap(f.cue,    "CUE");
    if let Some(r) = f.browse { cap(r, "BROWSE"); }
    cap(f.mt,     "MASTER TEMPO");   // key-lock button
    if let Some(r) = f.loop_in  { cap(r, "LOOP IN"); }
    if let Some(r) = f.loop_out { cap(r, "LOOP OUT"); }
    if let Some(r) = f.reloop   { cap(r, "RELOOP"); }
    if let Some(r) = f.jog_mode { cap(r, "JOG MODE"); }

    // ── Jog: spinning centre display (CDJ/XDJ platter position indicator) ────
    let r = f.jog.width() * 0.5;
    draw_jog_center(p, f.jog.center(), r * JOG_HUB_R, snap);
    // Drag-only so a still finger counts as a touch at once (vinyl: touch stops
    // the platter); click_and_drag only reported the touch once it moved.
    let jr = ui.interact(f.jog, Id::new("fp-jog"), Sense::drag());
    if jr.drag_started() { out.push(Event::Deck(ControlEvent::JogTouch { touched: true })); }
    if jr.drag_stopped() { out.push(Event::Deck(ControlEvent::JogTouch { touched: false })); }
    // Turning, as a platter turns: the finger's angle about the centre
    // (clockwise = forward), so a circular motion moves it and the radius
    // the finger is at does not matter. The platter's drawn angle follows.
    if jr.dragged() {
        if let Some(pp) = jr.interact_pointer_pos() {
            if let Some(turn) = jog_turn(f.jog.center(), r, pp - jr.drag_delta(), pp) {
                let (ang_id, rem_id) = (Id::new("fp-jog-angle"), Id::new("fp-jog-rem"));
                let ang: f32 = ctx.data(|d| d.get_temp(ang_id)).unwrap_or(0.0);
                ctx.data_mut(|d| d.insert_temp(ang_id, (ang + turn) % std::f32::consts::TAU));
                // One turn of the platter is one turn of a record at 33⅓ rpm
                // (1.8 s of track), so the centre display's marker and the
                // platter turn together. Fractions carry over so slow turns
                // are not lost.
                let rem: f32 = ctx.data(|d| d.get_temp(rem_id)).unwrap_or(0.0);
                let units = rem + turn * JOG_UNITS_PER_RAD;
                let whole = units.trunc();
                ctx.data_mut(|d| d.insert_temp(rem_id, units - whole));
                let dt = ui.input(|i| i.stable_dt).max(1e-3);
                let rpm = turn / std::f32::consts::TAU / dt * 60.0;
                if whole != 0.0 { out.push(Event::Deck(ControlEvent::JogDelta { delta: whole as i32, velocity_rpm: rpm })); }
            }
        }
    }

    // ── Tempo fader: slot + silver handle at the live pitch ──────────────────
    let ft  = f.fader;
    let pos = crate::input::speed_to_fader(snap.fader_speed, snap.tempo_range).clamp(0.0, 1.0);
    let hy  = ft.max.y - pos * ft.height();
    fader_slot(p, ft);
    fader_knob(p, ctx, chrome, ft, hy);
    // The handle overhangs the slot by half its height at either end, so the
    // touch area covers the handle's whole travel; and a drag moves the
    // fader by how far the finger moves from where it took hold, so grabbing
    // the handle anywhere (its overhanging edge at max or min included) does
    // not jump it. A tap off the handle sets the fader there.
    let fr = ui.interact(fader_touch(ft, &[f.mt]), Id::new("fp-fader"), Sense::click_and_drag());
    let grab_id = Id::new("fp-fader-grab");
    if fr.drag_started() {
        if let Some(pp) = fr.interact_pointer_pos() { ctx.data_mut(|d| d.insert_temp(grab_id, (pp.y, pos))); }
    }
    if fr.dragged() {
        if let (Some(pp), Some((y0, p0))) = (fr.interact_pointer_pos(), ctx.data(|d| d.get_temp::<(f32, f32)>(grab_id))) {
            let np = fader_drag(p0, y0, pp.y, ft.height());
            out.push(Event::Deck(ControlEvent::TempoFader { position: np }));
        }
    } else if fr.clicked() {
        if let Some(pp) = fr.interact_pointer_pos() {
            let np = ((ft.max.y - pp.y) / ft.height()).clamp(0.0, 1.0);
            out.push(Event::Deck(ControlEvent::TempoFader { position: np }));
        }
    }

    // ── Transport + buttons (targets; lit states are in the sprites) ─────────
    // PLAY acts on the PRESS (see draw_phone_side); second-finger cases were
    // decided when that finger landed.
    if play_resp.drag_started() || same_frame_tap(ui, f.play) || play2.pressed || play2.tapped { out.push(Event::Deck(ControlEvent::PlayPause)); }
    // CUE is momentary.  With Sense::click_and_drag egui only reported a drag
    // after the pointer moved and a still finger became a *click on release*,
    // so a steady hold sent PRESS on lift and never a RELEASE: the preview
    // started as the finger came off and ran on.  Sense::drag marks the widget
    // dragged the moment it is pressed, so drag_started/stopped are press/release.
    if cue_resp.drag_started() || cue2.pressed  || same_frame_tap(ui, f.cue) { out.push(Event::Deck(ControlEvent::Cue { pressed: true })); }
    if cue_resp.drag_stopped() || cue2.released || same_frame_tap(ui, f.cue) { out.push(Event::Deck(ControlEvent::Cue { pressed: false })); }

    if let Some(r) = f.loop_in  { rect_btn(ui, r, "fp-loopin",  None, out, ControlEvent::LoopIn); }
    if let Some(r) = f.loop_out { rect_btn(ui, r, "fp-loopout", None, out, ControlEvent::LoopOut); }
    if let Some(r) = f.reloop { round_btn(ui, r, "fp-reloop", None, out, ControlEvent::Reloop); }
    round_btn(ui, f.mt, "fp-mt", None, out, ControlEvent::KeyLockToggle);
    if let Some(r) = f.jog_mode { rect_btn(ui, r, "fp-jogmode", None, out, ControlEvent::JogModeToggle); }

    // ── Browse rotary ────────────────────────────────────────────────────────
    if let Some(r) = f.browse { browse_knob(ui, r, out); }

    // ── Portrait left column: TIME toggles elapsed/remain; AUTO CUE toggles
    //    cue-at-first-sound on load (lit while on, mirrored by the A.CUE badge). ──
    if let Some(r) = f.time_mode {
        let resp = ui.interact(r, Id::new("fp-time"), Sense::click());
        if snap.remain_mode { p.rect_filled(r, 3.0, tint(BLUE, 120)); }
        else if resp.is_pointer_button_down_on() { p.rect_filled(r, 3.0, tint(TEXT, 70)); }
        if resp.clicked() { out.push(Event::Ui(UiEvent::TimeMode)); }
    }
    if let Some(r) = f.auto_cue {
        let resp = ui.interact(r, Id::new("fp-acue"), Sense::click());
        if snap.auto_cue { p.rect_filled(r, 3.0, tint(BLUE, 120)); }
        else if resp.is_pointer_button_down_on() { p.rect_filled(r, 3.0, tint(TEXT, 70)); }
        if resp.clicked() { out.push(Event::Ui(UiEvent::AutoCue)); }
    }
    // TAG TRACK / REMOVE: tags/untags the highlighted browse track, or removes
    // the highlighted TAG LIST track; lit while that track is tagged.
    if let Some(r) = f.tag_track {
        let resp = ui.interact(r, Id::new("fp-tag"), Sense::click());
        if sel_tagged { p.rect_filled(r, 3.0, tint(BLUE, 120)); }
        else if resp.is_pointer_button_down_on() { p.rect_filled(r, 3.0, tint(TEXT, 70)); }
        if resp.clicked() { out.push(Event::Ui(UiEvent::TagTrack)); }
    }
    // BACK: up a level in BROWSE (LINK / a folder / a playlist), or out of the
    // TAG LIST / MENU screens.  Momentary — nothing to light.
    if let Some(r) = f.back {
        let resp = ui.interact(r, Id::new("fp-back"), Sense::click());
        if resp.is_pointer_button_down_on() { p.rect_filled(r, 3.0, tint(TEXT, 70)); }
        if resp.clicked() { out.push(Event::Deck(ControlEvent::Back)); }
    }
}

// ── Drawing ───────────────────────────────────────────────────────────────────

/// MENU: the settings list, or a page one of its rows opens (BACK returns).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuPage {
    #[default]
    List,
    /// The version, support and the deck's addresses.
    About,
    /// The stemd server stems are split on, and the last split.
    StemServer,
}

/// Draw the screen and collect the touch events it produced this frame.
/// Which screen the LCD shows; the top / middle band follows it.
#[derive(Clone, Copy)]
pub enum ScreenView<'a> {
    Playback, Browse(&'a Browser), Info, Perform, TagList, Menu(&'a Settings, usize, MenuPage),
    /// SOURCE (CDJ-3000 skin only): the browser's sources, the highlighted
    /// row, and where the loaded track came from.
    Source(&'a Browser, usize, Option<&'a crate::browser::Load>),
    /// LOAD PREVIOUS TRACK (CDJ-3000 skin only): earlier tracks, newest
    /// first, and the highlight.
    History(&'a [crate::browser::Load], Option<usize>),
}

pub fn draw(
    ctx:    &egui::Context,
    snap:   &DeckSnapshot,
    lay:    &Layout,
    view:   ScreenView,
    tag_list: &TagList,                        // tag marks in BROWSE + the TAG LIST screen
    face:   Option<&FaceLayout>,
    phone:  Option<&PhoneLayout>,              // iPhone: one of the two pages
    chrome: &mut ChromeCache,                  // baked jog / button sprites
    out:    &mut Vec<Event>,
) {
    egui::CentralPanel::default()
        .frame(egui::Frame::none())
        .show(ctx, |ui| {
            let h = lay.screen.height();

            // Phone CONTROLS page: no LCD at all — the deck body with the
            // readout strip and the faceplate controls.
            if let Some(PhoneLayout::Controls(f, strip)) = phone {
                ui.painter().rect_filled(ui.max_rect(), 0.0, FACE_BODY);
                draw_phone_strip(ui, snap, strip, out);
                draw_faceplate(ui, ctx, snap, f, false, chrome, out);
                draw_phone_pager(ui, ui.max_rect(), true, strip.bottom, out);
                return;
            }
            if phone.is_some() {
                // Deck body around the LCD (the shader rects inside it stay untouched).
                for part in cover(ui.max_rect(), lay.screen, lay.screen) {
                    ui.painter().rect_filled(part, 0.0, FACE_BODY);
                }
            }

            // Faceplate: paint the deck body behind everything (letterboxing
            // the window); the screen renders into its sub-rect over it and the
            // chrome sprites go on top at the end.
            if let Some(f) = face {
                for m in cover(ui.max_rect(), f.base, f.base) {
                    ui.painter().rect_filled(m, 0.0, BODY);
                }
                for part in cover(f.base, lay.screen, lay.screen) {
                    ui.painter().rect_filled(part, 0.0, FACE_BODY);
                }
            }

            let perform = matches!(view, ScreenView::Perform);
            // Ground everything except the two shader rects.  egui paints
            // after the waveform pass, so those must be left alone.  In PERFORM
            // the enlarged waveform lives in the compact strip instead.
            let wave_hole = if perform { perform_layout(lay.screen).wave } else { lay.wave };
            for r in cover(lay.screen, wave_hole, lay.overview) {
                ui.painter().rect_filled(r, 0.0, BG);
            }

            draw_left(ui, snap, lay, h, perform, out);
            match view {
                ScreenView::Perform => draw_perform(ui, snap, lay, h, out),
                _ => {
                    let active = match view {
                        ScreenView::Browse(_)  => Some(TopScreen::Browse),
                        ScreenView::Info       => Some(TopScreen::Info),
                        ScreenView::TagList    => Some(TopScreen::TagList),
                        ScreenView::Menu(..) => Some(TopScreen::Menu),
                        _ => None,
                    };
                    draw_keys(ui, lay, h, active, out);
                }
            }
            if matches!(view, ScreenView::Browse(_) | ScreenView::Source(..) | ScreenView::TagList | ScreenView::Menu(_, _, MenuPage::List)) {
                wheel_browse(ui, lay.screen, out);
            }
            match view {
                ScreenView::Perform => {}   // drawn above
                // BROWSE: the middle band (title + phase + enlarged waveform)
                // becomes the file list.  The source column, info row and the
                // overview keep running — the loaded track plays while you browse.
                ScreenView::Browse(browser) | ScreenView::Source(browser, ..) => draw_browse(ui, browser, tag_list, lay, h, snap.loading),
                // TAG LIST: the same list, of the tagged tracks.
                ScreenView::TagList => draw_tag_list(ui, tag_list, lay, h),
                // INFO: the middle band shows the loaded track's details.
                ScreenView::Info => draw_info_screen(ui, snap, lay, h),
                // MENU / UTILITY: the settings list.
                ScreenView::Menu(_, _, MenuPage::About) => draw_about(ui, &snap.ip_line, lay, h),
                ScreenView::Menu(_, _, MenuPage::StemServer) => draw_stem_server(ui, &snap.stem_server, lay, h),
                ScreenView::Menu(settings, cursor, MenuPage::List) => draw_menu(ui, settings, snap, cursor, lay, h, out),
                ScreenView::Playback | ScreenView::History(..) => {
                    draw_title(ui, snap, lay, h);
                    draw_phase(ui, snap, lay, h, out);
                    draw_wave_area(ui, snap, lay, h, out);
                }
            }
            draw_cue_call_keys(ui, lay, h, out);   // every mode, as on the unit
            draw_info(ui, snap, lay, h, out);
            draw_bottom(ui, snap, lay, h, out);

            if let Some(f) = face {
                // TAG TRACK lights when the highlighted browse track is tagged.
                let sel_tagged = match view {
                    ScreenView::Browse(b) => b.selected_entry().and_then(|e| e.load()).map_or(false, |l| tag_list.contains(l)),
                    ScreenView::TagList   => true,
                    _ => false,
                };
                draw_faceplate(ui, ctx, snap, f, sel_tagged, chrome, out);
            }
            if let Some(PhoneLayout::Screen(side)) = phone {
                let sel_tagged = match view {
                    ScreenView::Browse(b) => b.selected_entry().and_then(|e| e.load()).map_or(false, |l| tag_list.contains(l)),
                    ScreenView::TagList   => true,
                    _ => false,
                };
                draw_phone_side(ui, ctx, snap, side, sel_tagged, chrome, out);
                draw_phone_pager(ui, ui.max_rect(), false, side.bottom, out);
            }
        });
}

// ── BROWSE screen ─────────────────────────────────────────────────────────────

/// Filesystem list: a category header (the current folder) over a scrolling row
/// list with the highlighted row inverted, plus a right-hand detail pane.  Driven
/// by the select encoder / Load / Back (and the keyboard on desktop); the list
/// is presentation-only here — navigation state lives in `Browser`.
/// The middle band that BROWSE / INFO replace: the phase meter + enlarged
/// waveform.  Extends a hair below the waveform so the shader's bottom row of
/// beat ticks can't peek out from under the cover (egui fills to the float
/// edge; the GPU viewport rounds — a 1px sliver otherwise shows).
fn middle_band(lay: &Layout) -> Rect {
    Rect::from_min_max(
        Pos2::new(lay.wave.min.x, lay.phase.min.y),
        Pos2::new(lay.wave.max.x, lay.wave.max.y + 3.0),
    )
}

/// One row of a list screen (BROWSE / TAG LIST).
struct ListRow<'a> { name: &'a str, is_dir: bool, tagged: bool }

/// The browse-style list screen: `header` in the title bar, the rows in the
/// left pane with the highlighted one inverted and tagged tracks marked, and
/// a detail pane on the right (`detail` = kind label, name, action hint).
fn draw_list_screen(ui: &Ui, lay: &Layout, h: f32, header: &str, rows: &[ListRow],
                    selected: usize, empty: &str, detail: Option<(&str, &str, &str)>) {
    let hdr = lay.title;
    ui.painter().rect_filled(hdr, 0.0, BAR);
    text(ui, Pos2::new(hdr.min.x + h * 0.02, hdr.center().y), Align2::LEFT_CENTER, header, h * 0.030, TEXT);

    // Body spans the phase + enlarged-waveform region (covering the shader).
    let body = middle_band(lay);
    ui.painter().rect_filled(body, 0.0, BG);

    // Split: left list pane, right detail pane.
    let split   = body.min.x + body.width() * 0.58;
    let list    = Rect::from_min_max(body.min, Pos2::new(split, body.max.y));
    let detail_r = Rect::from_min_max(Pos2::new(split + h * 0.01, body.min.y), body.max);
    ui.painter().rect_filled(detail_r, 0.0, KEY_LO);

    let row_h = h * 0.052;
    let n_vis = (list.height() / row_h).floor().max(1.0) as usize;
    if rows.is_empty() {
        text(ui, list.center(), Align2::CENTER_CENTER, empty, h * 0.024, DIM);
        return;
    }

    // Scroll so the highlighted row stays roughly centred, clamped to the ends.
    let half  = n_vis / 2;
    let max_first = rows.len().saturating_sub(n_vis);
    let first = selected.saturating_sub(half).min(max_first);
    for slot in 0..n_vis {
        let idx = first + slot;
        if idx >= rows.len() { break; }
        let r   = &rows[idx];
        let y0  = list.min.y + slot as f32 * row_h;
        let row = Rect::from_min_max(Pos2::new(list.min.x, y0), Pos2::new(list.max.x, y0 + row_h));
        let sel = idx == selected;
        if sel { ui.painter().rect_filled(row, 2.0, TEXT); }   // inverted highlight
        let ink = if sel { BG } else if r.is_dir { TEXT } else { DIM };
        // egui's default font is Latin + a few symbols: ♪ renders, most arrows do
        // not.  Folders read as "name/", tracks get a ♪.
        let label = if r.is_dir { format!("{}/", r.name) } else { format!("♪  {}", r.name) };
        text(ui, Pos2::new(row.min.x + h * 0.02, row.center().y), Align2::LEFT_CENTER, label, h * 0.026, ink);
        // Tagged tracks carry a small mark at the row's right edge.
        if r.tagged {
            let m = Rect::from_center_size(Pos2::new(row.max.x - h * 0.03, row.center().y), Vec2::splat(h * 0.016));
            ui.painter().rect_filled(m, 2.0, if sel { BG } else { BLUE });
        }
    }

    if let Some((kind, name, hint)) = detail {
        let x = detail_r.min.x + h * 0.02;
        text(ui, Pos2::new(x, detail_r.min.y + h * 0.05), Align2::LEFT_CENTER, kind, h * 0.020,
             if kind == "FOLDER" { BLUE } else { ORANGE });
        text(ui, Pos2::new(x, detail_r.min.y + h * 0.11), Align2::LEFT_CENTER, name, h * 0.026, TEXT);
        text(ui, Pos2::new(x, detail_r.max.y - h * 0.04), Align2::LEFT_CENTER, hint, h * 0.018, DIM);
    }
}

fn draw_browse(ui: &Ui, browser: &Browser, tag_list: &TagList, lay: &Layout, h: f32, loading: Option<&str>) {
    let rows: Vec<ListRow> = browser.entries().iter().map(|e| ListRow {
        name: &e.name, is_dir: e.is_dir,
        tagged: e.load().map_or(false, |l| tag_list.contains(l)),
    }).collect();
    let header = browser.title().to_uppercase();
    let detail = browser.selected_entry().map(|e| {
        let tagged = e.load().map_or(false, |l| tag_list.contains(l));
        let hint = if e.is_dir { "LOAD: open folder" }
                   else if tagged { "LOAD: play  ·  TAG TRACK: untag" }
                   else { "LOAD: play  ·  TAG TRACK: tag" };
        (if e.is_dir { "FOLDER" } else if tagged { "TRACK  (TAGGED)" } else { "TRACK" }, e.name.as_str(), hint)
    });
    draw_list_screen(ui, lay, h, &header, &rows, browser.selected, "— empty —", detail);
    // A LOAD from this list shows its progress here too (the deck keeps the
    // browse screen up while the track comes in, as the unit does).
    draw_loading(ui, loading, lay.title, h);
}

/// TAG LIST: the tagged tracks, browse-style.  LOAD plays the highlighted
/// one; TAG TRACK / REMOVE drops it.
fn draw_tag_list(ui: &Ui, tag_list: &TagList, lay: &Layout, h: f32) {
    let rows: Vec<ListRow> = tag_list.entries().iter()
        .map(|e| ListRow { name: &e.name, is_dir: false, tagged: true }).collect();
    let header = format!("TAG LIST   {} / {}", tag_list.len(), TagList::MAX);
    let detail = tag_list.selected_entry().map(|e| ("TAGGED TRACK", e.name.as_str(), "LOAD: play  ·  TAG TRACK: remove"));
    draw_list_screen(ui, lay, h, &header, &rows, tag_list.selected,
                     "— no tagged tracks —   (BROWSE, then TAG TRACK)", detail);
}

/// MENU / UTILITY: the settings, one per row — label left, value right.  The
/// rotary moves the highlight and its press steps the value (as does tapping
/// the row); BACK or the MENU tab leaves.
/// "0.1.12 (1788413453)" on iOS — ios/build-rust.sh exports OPENDECK_VERSION
/// from Xcode's MARKETING_VERSION / CURRENT_PROJECT_VERSION; the crate version
/// elsewhere.
pub const APP_VERSION: &str = match option_env!("OPENDECK_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
pub const SUPPORT_LINE: &str = "support@audiodestrukt.com   ·   audiodestrukt.com/opendeck";

fn draw_menu(ui: &Ui, settings: &Settings, snap: &DeckSnapshot, cursor: usize, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    let p = ui.painter();
    let hdr = lay.title;
    p.rect_filled(hdr, 0.0, BAR);
    text(ui, Pos2::new(hdr.min.x + h * 0.02, hdr.center().y), Align2::LEFT_CENTER, "UTILITY", h * 0.030, TEXT);
    text(ui, Pos2::new(hdr.max.x - h * 0.02, hdr.center().y), Align2::RIGHT_CENTER,
         "select: step value   ·   BACK: exit", h * 0.020, DIM);

    let body = middle_band(lay);
    p.rect_filled(body, 0.0, BG);

    let pad   = h * 0.025;
    // Rows shrink to fit the band (the phone's is short).
    let menu  = crate::settings::menu();
    let row_h = (h * 0.062).min((body.height() - 2.0 * pad) / menu.len() as f32);
    for (i, (setting, label)) in menu.iter().enumerate() {
        let y0  = body.min.y + pad + i as f32 * row_h;
        let row = Rect::from_min_max(Pos2::new(body.min.x + pad, y0), Pos2::new(body.max.x - pad, y0 + row_h - h * 0.006));
        let (clicked, down) = tap(ui, row, &format!("menu-{i}"));
        let sel = i == cursor;
        p.rect_filled(row, 3.0, if sel { TEXT } else if down { KEY_HI } else { KEY_LO });
        let ink = if sel { BG } else { TEXT };
        text(ui, Pos2::new(row.min.x + h * 0.02, row.center().y), Align2::LEFT_CENTER, *label, h * 0.028, ink);
        text(ui, Pos2::new(row.max.x - h * 0.02, row.center().y), Align2::RIGHT_CENTER,
             menu_value(settings, snap, *setting),
             h * 0.028, if sel { BG } else { BLUE });
        if clicked { out.push(Event::Ui(UiEvent::MenuTap(i))); }
    }

}

/// A MENU row's value: the setting's, or what the deck knows now (STEMS
/// while the model downloads, STEM SERVER's status).  Both skins.
pub(crate) fn menu_value(settings: &Settings, snap: &DeckSnapshot, s: crate::settings::Setting) -> String {
    use crate::settings::Setting;
    match s {
        Setting::Stems => snap.stems.state.menu_value().unwrap_or_else(|| settings.value(s)),
        Setting::StemServer => snap.stem_server.summary(),
        _ => settings.value(s),
    }
}

/// MENU → STEM SERVER: where stems are split over the network, whether it
/// answers, what it runs, and how the last split went.  BACK returns.
fn draw_stem_server(ui: &Ui, st: &crate::stemdclient::Status, lay: &Layout, h: f32) {
    let p = ui.painter();
    let hdr = lay.title;
    p.rect_filled(hdr, 0.0, BAR);
    text(ui, Pos2::new(hdr.min.x + h * 0.02, hdr.center().y), Align2::LEFT_CENTER, "STEM SERVER", h * 0.030, TEXT);
    text(ui, Pos2::new(hdr.max.x - h * 0.02, hdr.center().y), Align2::RIGHT_CENTER, "BACK: return", h * 0.020, DIM);
    let body = middle_band(lay);
    p.rect_filled(body, 0.0, BG);
    let x = body.min.x + h * 0.045;
    let lines = st.lines(opendeck_types::time::Instant::now());
    let gap = (h * 0.040).min((body.height() - h * 0.06) / lines.len().max(1) as f32);
    for (i, (cap, val)) in lines.iter().enumerate() {
        let y = body.min.y + h * 0.03 + gap * i as f32;
        text(ui, Pos2::new(x, y), Align2::LEFT_TOP, *cap, h * 0.020, DIM);
        text(ui, Pos2::new(x + h * 0.22, y), Align2::LEFT_TOP, val, h * 0.024, if i == 0 { BLUE } else { TEXT });
    }
}

/// MENU → ABOUT: the version to quote, where to write, and this deck's
/// addresses on the network (for tools and other players).  BACK returns
/// to the list.
fn draw_about(ui: &Ui, ip_line: &str, lay: &Layout, h: f32) {
    let p = ui.painter();
    let hdr = lay.title;
    p.rect_filled(hdr, 0.0, BAR);
    text(ui, Pos2::new(hdr.min.x + h * 0.02, hdr.center().y), Align2::LEFT_CENTER, "ABOUT", h * 0.030, TEXT);
    text(ui, Pos2::new(hdr.max.x - h * 0.02, hdr.center().y), Align2::RIGHT_CENTER, "BACK: return", h * 0.020, DIM);
    let body = middle_band(lay);
    p.rect_filled(body, 0.0, BG);
    let x = body.min.x + h * 0.045;
    let mut y = body.min.y + h * 0.05;
    let mut line = |t: &str, size: f32, c: Color32, gap: f32| {
        text(ui, Pos2::new(x, y), Align2::LEFT_TOP, t, h * size, c);
        y += h * gap;
    };
    line(&format!("OpenDeck DJ  {APP_VERSION}"), 0.040, TEXT, 0.070);
    line(SUPPORT_LINE, 0.024, BLUE, 0.060);
    line("ON THE NETWORK", 0.020, DIM, 0.035);
    if ip_line.is_empty() { line("no network", 0.024, TEXT, 0.035); }
    for a in ip_line.split("  ·  ") { line(a.trim_start_matches("IP "), 0.024, TEXT, 0.035); }
}

/// INFO screen: the loaded track's details in the middle band — its own tags
/// (title/artist/album/genre/year/key) plus what the deck knows (analysed BPM,
/// length, format, memory points, file).  Same body region as BROWSE.
fn draw_info_screen(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32) {
    let p = ui.painter();
    // Header replaces the title bar.
    let hdr = lay.title;
    p.rect_filled(hdr, 0.0, BAR);
    text(ui, Pos2::new(hdr.min.x + h * 0.02, hdr.center().y), Align2::LEFT_CENTER,
         "INFO", h * 0.030, TEXT);
    text(ui, Pos2::new(hdr.max.x - h * 0.02, hdr.center().y), Align2::RIGHT_CENTER,
         snap.title, h * 0.026, DIM);

    let body = middle_band(lay);
    p.rect_filled(body, 0.0, BG);

    let t = snap.tags;
    let dash = "—".to_string();
    let or_dash = |v: &Option<String>| v.clone().unwrap_or_else(|| dash.clone());

    // Derived values.
    let sr_ch = (snap.sample_rate as f64 * snap.channels as f64).max(1.0);
    let secs  = snap.total_samples as f64 / sr_ch;
    let length = format!("{}:{:02}", (secs / 60.0) as u32, (secs % 60.0) as u32);
    let bpm = match (snap.bpm(), t.bpm) {
        (Some(a), Some(tg)) if (a - tg as f64).abs() > 0.05 => format!("{a:.1}  (tagged {tg:.1})"),
        (Some(a), _) => format!("{a:.1}"),
        (None, Some(tg)) => format!("{tg:.1}  (tagged)"),
        (None, None) => dash.clone(),
    };
    let format = format!("{} Hz · {} ch", snap.sample_rate, snap.channels);
    let memory = match snap.memory_cues.len() {
        0 => "none".to_string(), 1 => "1 point".to_string(), n => format!("{n} points"),
    };

    let link = format!("player {} · {}", snap.player, if snap.link_addr.is_empty() { "not sending" } else { snap.link_addr.as_str() });
    let rows: [(&str, String); 14] = [
        ("TITLE",   snap.title.to_string()),
        ("ARTIST",  or_dash(&t.artist)),
        ("ALBUM",   or_dash(&t.album)),
        ("GENRE",   or_dash(&t.genre)),
        ("YEAR",    or_dash(&t.year)),
        ("KEY",     or_dash(&t.key)),
        ("BPM",     bpm),
        ("LENGTH",  length),
        ("FORMAT",  format),
        ("MEMORY",  memory),
        ("FILE",    snap.file.to_string()),
        ("CPU",     format!("{:.0} %  of one core, this app", crate::cpumeter::process_pct())),
        ("LINK",    link),
        ("PLAYERS", snap.link_peers.clone()),
    ];

    // Two columns of label/value rows.
    let pad   = h * 0.025;
    let row_h = (body.height() - pad * 2.0) / rows.len() as f32;
    let lbl_x = body.min.x + pad;
    let val_x = body.min.x + h * 0.16;
    let max_w = body.max.x - pad - val_x;
    let fs    = (row_h * 0.62).min(h * 0.030);
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = body.min.y + pad + row_h * (i as f32 + 0.5);
        text(ui, Pos2::new(lbl_x, y), Align2::LEFT_CENTER, *label, fs * 0.72, DIM);
        // Elide long values so they never overrun the band.
        let mut v = value.clone();
        let est = |s: &str| s.chars().count() as f32 * fs * 0.55;
        if est(&v) > max_w {
            let keep = ((max_w / (fs * 0.55)) as usize).saturating_sub(1).max(1);
            v = format!("{}…", v.chars().take(keep).collect::<String>());
        }
        text(ui, Pos2::new(val_x, y), Align2::LEFT_CENTER, v, fs, TEXT);
        if i + 1 < rows.len() {
            let ly = body.min.y + pad + row_h * (i as f32 + 1.0);
            p.line_segment([Pos2::new(lbl_x, ly), Pos2::new(body.max.x - pad, ly)], Stroke::new(1.0_f32, FAINT));
        }
    }
}

/// Rects that tile `outer` minus two holes `a` and `b` (a above b, non-overlapping).
pub(crate) fn cover(outer: Rect, a: Rect, b: Rect) -> Vec<Rect> {
    let band = |y0: f32, y1: f32| Rect::from_min_max(Pos2::new(outer.min.x, y0), Pos2::new(outer.max.x, y1));
    vec![
        band(outer.min.y, a.min.y),
        Rect::from_min_max(Pos2::new(outer.min.x, a.min.y), Pos2::new(a.min.x, a.max.y)),
        Rect::from_min_max(Pos2::new(a.max.x, a.min.y), Pos2::new(outer.max.x, a.max.y)),
        band(a.max.y, b.min.y),
        Rect::from_min_max(Pos2::new(outer.min.x, b.min.y), Pos2::new(b.min.x, b.max.y)),
        Rect::from_min_max(Pos2::new(b.max.x, b.min.y), Pos2::new(outer.max.x, b.max.y)),
        band(b.max.y, outer.max.y),
    ]
}

pub(crate) fn text(ui: &Ui, pos: Pos2, a: Align2, s: impl ToString, size: f32, c: Color32) {
    ui.painter().text(pos, a, s, FontId::proportional(size), c);
}

/// The font size, at most `size`, that fits `s` on one line in `width`
/// (a stem key named by its file: "INSTRUMENTS", or longer).  Shrinks to
/// no less than 60 % of `size`; the caller clips anything longer still.
pub(crate) fn fit_size(ui: &Ui, s: &str, size: f32, width: f32) -> f32 {
    let w = ui.painter().layout_no_wrap(s.to_string(), FontId::proportional(size), Color32::WHITE).size().x;
    if w <= width || w <= 0.0 { size } else { (size * width / w).max(size * 0.6) }
}

// ── Jog-wheel centre display ────────────────────────────────────────────────
//
// The CDJ/XDJ jog centre: a "record" of fine radial spokes with a dark notch
// that sweeps clockwise at the playback position, a red cue-point hash fixed on
// the platter, a white segmented ring, and (in VINYL mode) a blue Vinyl badge at
// the hub.  Tune these against a `--faceplate` capture.

/// Spoke-ring outer radius as a fraction of the jog radius — inside the
/// platter's centre recess (`chrome::JOG_RECESS_R`), leaving its wall visible.
const JOG_HUB_R:  f32 =  0.300;

/// Draw the jog centre display. `center` is the platter hub in screen pixels,
/// `radius` the outer edge of the spoke ring.
fn draw_jog_center(p: &egui::Painter, center: Pos2, radius: f32, snap: &DeckSnapshot) {
    use std::f32::consts::{PI, TAU};
    let sr       = (snap.sample_rate as f32 * snap.channels as f32).max(1.0);
    let secs     = snap.position  as f32 / sr;
    let cue_secs = snap.cue_point as f32 / sr;
    const RPS: f32 = 100.0 / 3.0 / 60.0;              // 33⅓ rpm, like real vinyl
    let pos_ang = (secs     * RPS).fract() * TAU;     // playback notch angle
    let cue_ang = (cue_secs * RPS).fract() * TAU;     // cue hash angle (fixed)

    let spoke_out = radius;
    let spoke_in  = radius * 0.60;
    let ring_r    = radius * 0.52;
    let badge_r   = radius * 0.34;
    let dir = |a: f32| Vec2::new(a.cos(), a.sin());   // +angle = clockwise (y down)

    // Dark backing disc so the display reads on any platter photo.
    p.circle_filled(center, radius * 1.08, Color32::from_rgb(0x0c, 0x0c, 0x0e));

    // Spoke "record", with a swept dark notch at the playback position.
    let spokes   = 128;
    let gap_half = 0.10;                              // notch half-width, radians
    let grey     = Color32::from_rgb(0x96, 0x98, 0x9e);
    for i in 0..spokes {
        let a = i as f32 / spokes as f32 * TAU;
        let mut d = (a - pos_ang).rem_euclid(TAU);
        if d > PI { d -= TAU; }
        if d.abs() < gap_half { continue; }          // leave the notch dark
        p.line_segment([center + dir(a) * spoke_in, center + dir(a) * spoke_out],
                       Stroke::new(1.2_f32, grey));
    }
    // Bright leading edge of the notch = exact playback position (kept in-band).
    p.line_segment([center + dir(pos_ang) * spoke_in, center + dir(pos_ang) * spoke_out],
                   Stroke::new(2.2_f32, Color32::WHITE));

    // Cue-point hash (red): a short bold tick on the outer edge, fixed on the
    // platter at the cue angle.
    p.line_segment([center + dir(cue_ang) * (spoke_in + (spoke_out - spoke_in) * 0.45),
                    center + dir(cue_ang) * spoke_out],
                   Stroke::new(3.2_f32, RED));

    // White segmented inner ring.
    let segs = 36;
    for i in 0..segs {
        let a0 = i as f32 / segs as f32 * TAU;
        let a1 = a0 + (TAU / segs as f32) * 0.55;
        let mut prev = center + dir(a0) * ring_r;
        for s in 1..=3 {
            let a = a0 + (a1 - a0) * s as f32 / 3.0;
            let cur = center + dir(a) * ring_r;
            p.line_segment([prev, cur], Stroke::new(2.0_f32, Color32::from_gray(0xeb)));
            prev = cur;
        }
    }
    p.circle_stroke(center, ring_r * 0.86, Stroke::new(1.5_f32, Color32::from_gray(0xd2)));

    // Hub badge: blue "Vinyl" in JOG MODE = VINYL, a plain dark hub in CDJ mode
    // (the unit only shows the badge in vinyl mode).
    if snap.jog_vinyl {
        p.circle_filled(center, badge_r, Color32::from_rgb(0x60, 0x96, 0xc4));
        p.circle_stroke(center, badge_r, Stroke::new(1.5_f32, Color32::from_gray(0xe6)));
        p.text(center, Align2::CENTER_CENTER, "Vinyl",
               FontId::proportional(badge_r * 0.62), Color32::from_rgb(0x14, 0x1e, 0x2d));
    } else {
        p.circle_filled(center, badge_r, Color32::from_gray(0x22));
        p.circle_stroke(center, badge_r, Stroke::new(1.5_f32, Color32::from_gray(0x80)));
    }
}

/// A touch target.  Returns (tapped, held): tapped on a lift inside the
/// rect.  Not egui's click: that drops a touch that wobbles more than 6
/// points, one held longer than 0.8 s, and a second finger (another finger
/// already on the jog or the fader), so keys on the iPad missed taps.  Here
/// a lift inside counts after up to [`TAP_SLOP`] points of travel, a press
/// and lift in one frame counts, and a second finger counts too.
pub(crate) fn tap(ui: &Ui, r: Rect, name: &str) -> (bool, bool) {
    let id = Id::new(name);
    let resp = ui.interact(r, id, Sense::drag());
    let sec = second_touches_in(ui, name, &[(r, false)])[0];
    let start = id.with("tap-start");
    if resp.drag_started() {
        let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(r.center());
        ui.data_mut(|d| d.insert_temp(start, at));
    }
    let lifted = resp.drag_stopped() && {
        let from: Pos2 = ui.data(|d| d.get_temp(start)).unwrap_or(r.center());
        let to = release_pos(ui).unwrap_or(from);
        r.contains(to) && from.distance(to) <= TAP_SLOP
    };
    (lifted || same_frame_tap(ui, r) || sec.tapped, resp.is_pointer_button_down_on() || sec.down)
}

/// How far a finger may travel and still tap.
const TAP_SLOP: f32 = 24.0;

/// Where the pointer was released this frame, if it was.
fn release_pos(ui: &Ui) -> Option<Pos2> {
    ui.input(|i| i.events.iter().rev().find_map(|e| match e {
        egui::Event::PointerButton { pos, pressed: false, .. } => Some(*pos),
        _ => None,
    }))
}

/// A stem's touch control, shared by both skins.  A drag along the control
/// (`horizontal`, else upward) moves the level from where it is, so a touch
/// never jumps it; a tap with no drag toggles it full ↔ off when
/// `tap_toggles`.  Returns the new level, if it changed.  Inert unless
/// `enabled` (stems still loading, or none for this track).
pub(crate) fn stem_touch(ui: &Ui, r: Rect, name: &str, gain: f32, horizontal: bool, tap_toggles: bool, enabled: bool) -> Option<f32> {
    let resp = ui.interact(r, Id::new(name), Sense::drag());
    if !enabled { return None; }
    let toggled = || Some(if gain > 0.0 { 0.0 } else { 1.0 });
    let moved_id = Id::new((name, "stem-moved"));
    if resp.drag_started() { ui.ctx().data_mut(|d| d.insert_temp(moved_id, 0.0f32)); }
    let moved: f32 = ui.ctx().data(|d| d.get_temp(moved_id)).unwrap_or(0.0);
    if resp.dragged() {
        let d = resp.drag_delta();
        let moved = moved + d.length();
        ui.ctx().data_mut(|dd| dd.insert_temp(moved_id, moved));
        // A few points of slop before a touch counts as a drag, so a tap
        // that wobbles still toggles.
        if moved > 6.0 {
            let along = if horizontal { d.x / r.width() } else { -d.y / (r.height() * 1.5) };
            let g = (gain + along).clamp(0.0, 1.0);
            return (g != gain).then_some(g);
        }
    }
    if tap_toggles && ((resp.drag_stopped() && moved <= 6.0) || same_frame_tap(ui, r)) { return toggled(); }
    None
}

/// Touch key: slate face, main label, optional "– SUB" line.  `lit` is the
/// engaged state; the face also brightens while the finger is down.
fn key(ui: &Ui, r: Rect, name: &str, main: &str, sub: &str, h: f32, lit: Option<Color32>) -> bool {
    let (clicked, down) = tap(ui, r, name);
    let face = if let Some(c) = lit { c } else if down { KEY_HI } else { KEY };
    ui.painter().rect_filled(r, 2.0, face);
    let big = h * 0.032;
    if sub.is_empty() {
        text(ui, r.center(), Align2::CENTER_CENTER, main, big, TEXT);
    } else {
        text(ui, Pos2::new(r.center().x, r.center().y - h * 0.013), Align2::CENTER_CENTER, main, big, TEXT);
        text(ui, Pos2::new(r.center().x, r.center().y + h * 0.020), Align2::CENTER_CENTER, format!("– {sub}"), h * 0.019, TEXT);
    }
    clicked
}

/// Caption with bracket ticks either side, as over CUE/LOOP and CALL.
fn bracket_caption(ui: &Ui, r: Rect, s: &str, h: f32) {
    let y = r.min.y - h * 0.016;
    text(ui, Pos2::new(r.center().x, y), Align2::CENTER_CENTER, s, h * 0.018, DIM);
    let tw = s.len() as f32 * h * 0.010;
    let p = ui.painter();
    for (x0, x1) in [(r.min.x, r.center().x - tw), (r.center().x + tw, r.max.x)] {
        p.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(1.0_f32, FAINT));
        p.line_segment([Pos2::new(x0, y), Pos2::new(x0, y + 4.0)], Stroke::new(1.0_f32, FAINT));
        p.line_segment([Pos2::new(x1, y), Pos2::new(x1, y + 4.0)], Stroke::new(1.0_f32, FAINT));
    }
}

pub(crate) fn fmt_time(secs: f64) -> String {
    let m  = (secs / 60.0).floor();
    let s  = (secs - m * 60.0).floor();
    let ms = ((secs - m * 60.0 - s) * 1000.0).floor();
    format!("{:02.0}:{:02.0}.{:03.0}", m, s, ms)
}

// ── Left column ───────────────────────────────────────────────────────────────

/// The left column.  In PERFORM the top (logo / LINK / FILE) gives way to the
/// perform controls, but PLAYER and SLIP below stay, as on the unit.
fn draw_left(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, perform: bool, out: &mut Vec<Event>) {
    let p = ui.painter();
    if !perform {
        // rekordbox-style logo cell.
        let l = lay.logo;
        p.rect_filled(l, 2.0, KEY_LO);
        let c = Pos2::new(l.center().x, l.center().y - h * 0.02);
        p.circle_stroke(c, h * 0.022, Stroke::new(2.0_f32, TEXT));
        p.circle_filled(c, h * 0.008, TEXT);
        text(ui, Pos2::new(l.center().x, l.max.y - h * 0.022), Align2::CENTER_CENTER, "freedj", h * 0.018, TEXT);

        if key(ui, lay.link, "src-link", "LINK", "", h, None) {
            out.push(Event::Ui(UiEvent::Source(Source::Link)));
        }
        if key(ui, lay.usb, "src-usb", "FILE", "", h, None) {
            out.push(Event::Ui(UiEvent::Source(Source::Usb)));
        }
        // Green bar down the left edge of the selected source only.
        let sel = if snap.source_link { lay.link } else { lay.usb };
        ui.painter().rect_filled(Rect::from_min_size(sel.min, Vec2::new(h * 0.008, sel.height())), 0.0, GREEN);
    }

    // PLAYER n — dim text standalone; a solid blue box once a Link peer is heard.
    let pl = lay.player;
    let (cap_c, num_c) = if snap.linked {
        p.rect_filled(pl, 2.0, BLUE);
        (TEXT, TEXT)
    } else {
        (FAINT, FAINT)
    };
    text(ui, Pos2::new(pl.center().x, pl.min.y + h * 0.018), Align2::CENTER_CENTER, "PLAYER", h * 0.018, cap_c);
    text(ui, Pos2::new(pl.center().x, pl.center().y + h * 0.020), Align2::CENTER_CENTER, &snap.player.to_string(), h * 0.075, num_c);

    // SLIP: blue when engaged; brighter while actually shadowing (a loop or
    // held hot cue is in progress), as the unit's key blinks then.
    let slip_lit = if snap.slip_shadow.is_some() { Some(Color32::from_rgb(0x6f, 0xb0, 0xff)) }
                   else if snap.slip { Some(BLUE) } else { None };
    if key(ui, lay.slip, "slip", "SLIP", "", h, slip_lit) {
        out.push(Event::Deck(ControlEvent::SlipToggle));
    }
}

// ── Touch-key row ─────────────────────────────────────────────────────────────

/// The top row of screen keys.  `active` lights the key of the screen that is
/// currently showing (BROWSE / INFO), so the tab reads as selected.
fn draw_keys(ui: &Ui, lay: &Layout, h: f32, active: Option<TopScreen>, out: &mut Vec<Event>) {
    let r = lay.keys;
    let keys = [
        ("BROWSE", "SEARCH",    TopScreen::Browse),
        ("TAG LIST", "",        TopScreen::TagList),
        ("INFO", "LINK INFO",   TopScreen::Info),
        ("MENU", "UTILITY",     TopScreen::Menu),
        ("PERFORM", "",         TopScreen::Perform),
    ];
    let gap = 2.0;
    let kw = (r.width() - gap * (keys.len() as f32 - 1.0)) / keys.len() as f32;
    for (i, (m, s, which)) in keys.iter().enumerate() {
        let x0 = r.min.x + i as f32 * (kw + gap);
        let kr = Rect::from_min_max(Pos2::new(x0, r.min.y), Pos2::new(x0 + kw, r.max.y));
        let lit = (active == Some(*which)).then_some(BLUE);
        if key(ui, kr, m, m, s, h, lit) {
            out.push(Event::Ui(UiEvent::Screen(*which)));
        }
    }
    // PERFORM's expand glyph, top-right.
    let last = Rect::from_min_max(Pos2::new(r.max.x - kw, r.min.y), r.max);
    expand_glyph(ui, last, h);
}

/// The little ⤢ "expand" glyph in the top-right corner of the PERFORM key.
fn expand_glyph(ui: &Ui, key_rect: Rect, h: f32) {
    let c = Pos2::new(key_rect.max.x - h * 0.020, key_rect.min.y + h * 0.020);
    let d = h * 0.009;
    let st = Stroke::new(1.5_f32, TEXT);
    let p = ui.painter();
    p.line_segment([Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)], st);
    p.line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x + d * 0.2, c.y - d)], st);
    p.line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x + d, c.y - d * 0.2)], st);
    p.line_segment([Pos2::new(c.x - d, c.y + d), Pos2::new(c.x - d * 0.2, c.y + d)], st);
    p.line_segment([Pos2::new(c.x - d, c.y + d), Pos2::new(c.x - d, c.y + d * 0.2)], st);
}

/// PERFORM in STEMS mode: pads 1–3 are DRUMS / VOCAL / HARMONICS (tap to
/// mute or bring back, drag up or down to set a level; the fill shows it),
/// pad 4 is FULL MIX (every stem back to full: the original track).  A
/// four-stem track (a stem file, a 4-stem split) has a stem on every pad,
/// named as its file names them, and FULL MIX on the BANK key.
fn draw_stem_pad(ui: &Ui, snap: &DeckSnapshot, i: usize, r: Rect, h: f32, out: &mut Vec<Event>) {
    let ready = snap.stems.state.playable();
    let p = ui.painter();
    if i >= snap.stems.count() {
        let (clicked, down) = tap(ui, r, "pf-stem-full");
        let changed = ready && snap.stems.changed();
        p.rect_filled(r, 3.0, if down && ready { KEY_HI } else if changed { KEY } else { KEY_LO });
        text(ui, r.center(), Align2::CENTER_CENTER, "FULL MIX", h * 0.030, if changed { TEXT } else { DIM });
        if clicked && ready { out.push(Event::Ui(UiEvent::StemsFullMix)); }
        return;
    }
    let g = snap.stems.gains[i];
    if let Some(gain) = stem_touch(ui, r, &format!("pf-stem{i}"), g, false, true, ready) {
        out.push(Event::Ui(UiEvent::StemGain { stem: i, gain }));
    }
    p.rect_filled(r, 3.0, KEY_LO);
    if ready && g > 0.0 {
        let fill = Rect::from_min_max(Pos2::new(r.min.x, r.max.y - r.height() * g), r.max);
        p.rect_filled(fill, 3.0, tint(BLUE, 200));
    }
    let c = if !ready { FAINT } else if g > 0.0 { TEXT } else { DIM };
    let name = snap.stems.labels.get(i).map_or("", String::as_str);
    let size = fit_size(ui, name, h * 0.030, r.width() - h * 0.02);
    p.with_clip_rect(r).text(Pos2::new(r.center().x, r.center().y - h * 0.010), Align2::CENTER_CENTER, name, FontId::proportional(size), c);
    let sub = match snap.stems.state {
        StemsState::Ready => format!("{:.0}%", g * 100.0),
        StemsState::Loading => "LOADING".into(),
        StemsState::Splitting(p) => format!("SPLITTING {p}%"),
        StemsState::Downloading(p) => format!("DOWNLOADING {p}%"),
        StemsState::Preparing => "PREPARING".into(),
        StemsState::NoMemory => "NEEDS MORE MEMORY".into(),
        _ => "NO STEMS".into(),
    };
    text(ui, Pos2::new(r.center().x, r.max.y - h * 0.018), Align2::CENTER_CENTER, sub, h * 0.016, c);
}

/// PERFORM screen: left-column controls (HOT CUE / BEAT JUMP mode pair,
/// DELETE –CALL, BANK), the phase meter at the top, a compact waveform strip
/// (the shader viewport moves there), and four pads — hot cues A–D or E–H
/// (BANK), or ±1/±4-beat jumps in BEAT JUMP mode — then the BEAT LOOP row.
/// PERFORM stays lit in the tab row's last slot; tapping it exits.  CUE/LOOP + CALL, PLAYER/SLIP and
/// the info row are drawn by the caller as in every mode.
fn draw_perform(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    use crate::input::PerformMode as PM;
    let pl = perform_layout(lay.screen);
    let p = ui.painter();
    let hot = snap.perform_mode == PM::HotCue;

    // ── Left column ──────────────────────────────────────────────────────────
    // Pad-mode pair: the selected mode is a light key with dark text, as on the
    // unit; small type so "BEAT JUMP" fits the narrow column.
    let light = Color32::from_rgb(0xd8, 0xdc, 0xe2);
    for (r, name, label, sel, mode) in [
        (pl.mode_hotcue,   "pf-hotcue",   "HOT CUE",   hot,  PM::HotCue),
        (pl.mode_beatjump, "pf-beatjump", "BEAT JUMP", snap.perform_mode == PM::BeatJump, PM::BeatJump),
    ] {
        let (clicked, down) = tap(ui, r, name);
        p.rect_filled(r, 2.0, if sel { light } else if down { KEY_HI } else { KEY });
        text(ui, r.center(), Align2::CENTER_CENTER, label, h * 0.019, if sel { Color32::BLACK } else { TEXT });
        if clicked { out.push(Event::Ui(UiEvent::PerformMode(mode))); }
    }
    let stems = snap.perform_mode == PM::Stems;
    // DELETE and BANK act on hot cues; in STEMS mode they rest, except
    // that BANK is FULL MIX when all four pads are stems.
    if key(ui, pl.delete_call, "pf-delete", "DELETE", "CALL", h, snap.perform_delete.then_some(RED)) && !stems {
        out.push(Event::Ui(UiEvent::PerformDelete));
    }
    if stems && snap.stems.count() >= pl.pads.len() {
        let ready = snap.stems.state.playable();
        if key(ui, pl.bank, "pf-stem-full", "FULL", "MIX", h, (ready && snap.stems.changed()).then_some(BLUE)) && ready {
            out.push(Event::Ui(UiEvent::StemsFullMix));
        }
    } else if key(ui, pl.bank, "pf-bank", "BANK", if snap.perform_bank == 0 { "A–D" } else { "E–H" }, h,
           (snap.perform_bank == 1).then_some(BLUE)) && !stems {
        out.push(Event::Ui(UiEvent::PerformBank));
    }
    // STEMS (MENU → STEMS on): the pads become the stem controls; tap
    // again to go back to hot cues.
    if snap.stems.state != StemsState::Off {
        let sub = match snap.stems.state { StemsState::Loading | StemsState::Splitting(_) | StemsState::Downloading(_) | StemsState::Preparing => "LOADING", StemsState::None => "NONE", _ => "" };
        if key(ui, pl.mode_stems, "pf-stems", "STEMS", sub, h, stems.then_some(BLUE)) {
            out.push(Event::Ui(UiEvent::PerformMode(if stems { PM::HotCue } else { PM::Stems })));
        }
    }

    // ── Phase meter + Bars, moved to the top ─────────────────────────────────
    draw_phase_at(ui, snap, pl.phase, pl.bars, h, out);

    // ── Pads ────────────────────────────────────────────────────────────────
    let sr_ch = (snap.sample_rate as f32 * snap.channels as f32).max(1.0);
    let pad_green = Color32::from_rgb(0x2c, 0x8f, 0x44);   // a set hot cue (the unit's default colour)
    for (i, r) in pl.pads.iter().enumerate() {
        let name = format!("pf-pad{i}");
        // Pads are press/release (not click): a set hot cue plays on press and,
        // under SLIP, its release returns to the shadow.
        // Sense::drag (not click_and_drag): a still finger then reports press
        // and release immediately instead of a click on lift with no release.
        let resp = ui.interact(*r, Id::new(&name), Sense::drag());
        let tap = same_frame_tap(ui, *r);
        let (pressed, released, down) = (resp.drag_started() || tap, resp.drag_stopped() || tap, resp.is_pointer_button_down_on());
        let clicked = pressed;
        match snap.perform_mode {
            PM::HotCue => {
                let slot   = snap.perform_bank * 4 + i as u8;
                let letter = (b'A' + slot) as char;
                let set    = snap.hot_cues[slot as usize];
                let face = match set {
                    Some(_) if snap.perform_delete => tint(RED, 210),
                    Some(_)                        => snap.hot_color(slot as usize, pad_green),
                    None if down                   => KEY_HI,
                    None                           => KEY,
                };
                p.rect_filled(*r, 3.0, face);
                let lift = if set.is_some() { h * 0.012 } else { 0.0 };
                text(ui, Pos2::new(r.center().x, r.center().y - lift), Align2::CENTER_CENTER, letter, h * 0.046, TEXT);
                if let Some(pos) = set {
                    let s = pos as f32 / sr_ch;
                    text(ui, Pos2::new(r.center().x, r.max.y - h * 0.018), Align2::CENTER_CENTER,
                         format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0), h * 0.017, TEXT);
                }
                if clicked {
                    let ev = match (set, snap.perform_delete) {
                        (Some(_), true)  => ControlEvent::HotCueDelete  { slot },
                        (Some(_), false) => ControlEvent::HotCueTrigger { slot, held: true },
                        (None, _)        => ControlEvent::HotCueSet     { slot },
                    };
                    out.push(Event::Deck(ev));
                }
                if released && set.is_some() && !snap.perform_delete {
                    out.push(Event::Deck(ControlEvent::HotCueRelease { slot }));
                }
            }
            PM::Stems => draw_stem_pad(ui, snap, i, *r, h, out),
            PM::BeatJump => {
                let (label, beats) = [("◀ 4", -4.0f32), ("◀ 1", -1.0), ("1 ▶", 1.0), ("4 ▶", 4.0)][i];
                p.rect_filled(*r, 3.0, if down { KEY_HI } else { KEY });
                text(ui, Pos2::new(r.center().x, r.center().y - h * 0.010), Align2::CENTER_CENTER, label, h * 0.040, TEXT);
                text(ui, Pos2::new(r.center().x, r.max.y - h * 0.018), Align2::CENTER_CENTER, "BEATS", h * 0.016, DIM);
                if clicked { out.push(Event::Deck(ControlEvent::BeatJump { beats })); }
            }
        }
    }

    // ── BEAT LOOP row ───────────────────────────────────────────────────────
    // Tap a length to loop that many beats from the current beat; the running
    // loop's pad lights amber (the unit's loop colour); tap it again to exit.
    text(ui, pl.beatloop_lbl.center(), Align2::CENTER_CENTER, "BEAT LOOP", h * 0.016, DIM);
    let amber = Color32::from_rgb(0xfa, 0xc8, 0x28);
    for (i, r) in pl.beatloop.iter().enumerate() {
        let (label, beats) = [("1/2", 0.5f32), ("1", 1.0), ("2", 2.0), ("4", 4.0), ("8", 8.0), ("16", 16.0)][i];
        let running = snap.loop_active && (snap.loop_beats - beats).abs() < 1e-3;
        let (clicked, down) = tap(ui, *r, &format!("pf-bl{i}"));
        p.rect_filled(*r, 3.0, if running { amber } else if down { KEY_HI } else { KEY });
        p.rect_stroke(*r, 3.0, Stroke::new(1.0_f32, if running { amber } else { tint(amber, 110) }));
        text(ui, r.center(), Align2::CENTER_CENTER, label, h * 0.036, if running { Color32::BLACK } else { TEXT });
        if clicked { out.push(Event::Deck(ControlEvent::BeatLoop { beats, held: false })); }
    }

    // ── PERFORM key, lit, in its tab slot; tap to exit ───────────────────────
    if key(ui, pl.perform_key, "PERFORM", "PERFORM", "", h, Some(BLUE)) {
        out.push(Event::Ui(UiEvent::Screen(TopScreen::Perform)));
    }
    expand_glyph(ui, pl.perform_key, h);
}

// ── Title bar ─────────────────────────────────────────────────────────────────

fn draw_title(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32) {
    let r = lay.title;
    ui.painter().rect_filled(r, 0.0, BAR);
    text(ui, Pos2::new(r.min.x + h * 0.02, r.center().y), Align2::LEFT_CENTER, format!("♪ {}", snap.title), h * 0.036, TEXT);
    draw_loading(ui, snap.loading, r, h);
    // Key badge + key name, right.  We don't detect key; show the file's own
    // key tag when it has one (ID3 TKEY / INITIALKEY), else a dash.
    let kx = r.max.x - h * 0.02;
    let key = snap.tags.key.as_deref().unwrap_or("--");
    text(ui, Pos2::new(kx, r.center().y), Align2::RIGHT_CENTER, key, h * 0.034, TEXT);
    let badge = Rect::from_center_size(Pos2::new(kx - h * 0.075, r.center().y), Vec2::new(h * 0.030, h * 0.030));
    ui.painter().rect_filled(badge, 2.0, KEY);
    text(ui, badge.center(), Align2::CENTER_CENTER, "b#", h * 0.017, TEXT);
}

/// LOADING readout in the title bar while a track is on the loader thread:
/// the name of the track in flight and a sweeping bar under it, right of the
/// current title (which keeps playing).  Gone the frame the load lands.
fn draw_loading(ui: &Ui, loading: Option<&str>, bar: Rect, h: f32) {
    let Some(name) = loading else { return };
    let w = bar.width() * 0.34;
    let r = Rect::from_min_max(Pos2::new(bar.max.x - w - h * 0.14, bar.min.y), Pos2::new(bar.max.x - h * 0.14, bar.max.y));
    ui.painter().rect_filled(r, 0.0, BAR);
    // Fit the name to the box (about 0.55 em per glyph at this size).
    let budget = ((w - h * 0.02) / (h * 0.026 * 0.55)) as usize;
    let room = budget.saturating_sub("LOADING  ".len());
    let shown: String = if name.chars().count() > room && room > 1 {
        name.chars().take(room - 1).chain(std::iter::once('…')).collect()
    } else { name.to_string() };
    text(ui, Pos2::new(r.min.x + h * 0.01, r.center().y - h * 0.006), Align2::LEFT_CENTER, format!("LOADING  {shown}"), h * 0.026, ORANGE);
    // Indeterminate sweep: a short segment moving along the bottom edge.
    let t = ui.input(|i| i.time) as f32;
    let track = Rect::from_min_max(Pos2::new(r.min.x + h * 0.01, r.max.y - h * 0.010), Pos2::new(r.max.x - h * 0.01, r.max.y - h * 0.004));
    ui.painter().rect_filled(track, 0.0, KEY_LO);
    let seg = track.width() * 0.25;
    let x = track.min.x + (t * 0.8).fract() * (track.width() - seg);
    ui.painter().rect_filled(Rect::from_min_max(Pos2::new(x, track.min.y), Pos2::new(x + seg, track.max.y)), 0.0, ORANGE);
    ui.ctx().request_repaint();
}

// ── Phase meter + beat countdown ──────────────────────────────────────────────

fn draw_phase(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    draw_phase_at(ui, snap, lay.phase, lay.bars, h, out);
}

/// Bars.beats from the playhead to the next of `cues` (sorted or not), on the
/// beat grid — the "Bars" countdown beside the phase meter.  None without a
/// grid or with no cue ahead.
pub(crate) fn bars_to_next(snap: &DeckSnapshot, cues: impl Iterator<Item = u64>) -> Option<(u32, u32)> {
    let g = snap.beat_grid?;
    if g.bpm <= 0.0 { return None; }
    let pos = snap.position;
    let next = cues.filter(|&c| c > pos).min()?;
    let per_beat = snap.sample_rate as f64 * 60.0 / g.bpm * snap.channels as f64;
    let beats = ((next - pos) as f64 / per_beat).round() as u32;
    Some((beats / 4, beats % 4))
}

/// Phase meter + Bars readouts at explicit rects (PERFORM moves them to the
/// top of the screen).
fn draw_phase_at(ui: &Ui, snap: &DeckSnapshot, r: Rect, b: Rect, h: f32, out: &mut Vec<Event>) {
    // Touching the slot switches between the two views, as on the unit.
    let (toggle, _) = tap(ui, r, "phase-meter");
    if toggle { out.push(Event::Ui(UiEvent::PhaseMeterView)); }

    if snap.phase_ticks_view {
        draw_phase_ticks(ui, snap, r, h);
    } else {
        draw_phase_boxes(ui, snap, r, h);
    }

    // GRID ADJUST: the Bars slot carries the three grid keys instead, as on
    // the unit — RESET, SNAP GRID (CUE), SHIFT GRID (CUE).
    if snap.zoom_grid_mode {
        use crate::input::GridAdjust as GA;
        let gap = h * 0.006;
        let kw = (b.width() - 2.0 * gap) / 3.0;
        for (i, (main, sub, op)) in [("RESET", "", GA::Reset), ("SNAP", "GRID(CUE)", GA::SnapCue), ("SHIFT", "GRID(CUE)", GA::ShiftCue)].into_iter().enumerate() {
            let kr = Rect::from_min_size(Pos2::new(b.min.x + i as f32 * (kw + gap), b.min.y), Vec2::new(kw, b.height()));
            let (clicked, down) = tap(ui, kr, &format!("grid-key-{i}"));
            ui.painter().rect_filled(kr, 2.0, if down { KEY_HI } else { KEY });
            if sub.is_empty() {
                text(ui, kr.center(), Align2::CENTER_CENTER, main, h * 0.022, TEXT);
            } else {
                text(ui, Pos2::new(kr.center().x, kr.center().y - h * 0.011), Align2::CENTER_CENTER, main, h * 0.022, TEXT);
                text(ui, Pos2::new(kr.center().x, kr.center().y + h * 0.012), Align2::CENTER_CENTER, sub, h * 0.015, DIM);
            }
            if clicked { out.push(Event::Ui(UiEvent::GridAdjust(op))); }
        }
        return;
    }

    // "Bars" readouts: orange counts bars.beats to the next memory point,
    // blue to the next hot cue.
    let row = r.height() / 2.0;
    let fs = h * 0.026;
    let fmt = |v: Option<(u32, u32)>| v.map(|(bars, beats)| format!("{bars:02}.{beats}")).unwrap_or_else(|| "--.-".into());
    let memory_cue = bars_to_next(snap, snap.memory_cues.iter().copied());
    let hot_cue    = bars_to_next(snap, snap.hot_cues.iter().flatten().copied());
    text(ui, Pos2::new(b.min.x, b.min.y + row * 0.5), Align2::LEFT_CENTER, fmt(memory_cue), fs, ORANGE);
    text(ui, Pos2::new(b.min.x + h * 0.078, b.min.y + row * 0.5), Align2::LEFT_CENTER, "Bars", h * 0.020, ORANGE);
    text(ui, Pos2::new(b.min.x, b.min.y + row * 1.5), Align2::LEFT_CENTER, fmt(hot_cue), fs, BLUE);
    text(ui, Pos2::new(b.min.x + h * 0.078, b.min.y + row * 1.5), Align2::LEFT_CENTER, "Bars", h * 0.020, BLUE);
}

/// Beat display: two rows of four outlined boxes, as on the unit's phase
/// meter.  Top row = bar within the 4-bar phrase; bottom row = beat within
/// the bar.  Each advances its own current cell solid; the bottom cycles
/// every bar, the top every phrase.
fn draw_phase_boxes(ui: &Ui, snap: &DeckSnapshot, r: Rect, h: f32) {
    let p = ui.painter();
    let gap = h * 0.006;
    let row_h = (r.height() - gap) / 2.0;
    let cell_w = (r.width() - 3.0 * gap) / 4.0;
    let bar  = snap.bar_in_phrase();   // top row: 1–4 bars
    let beat = snap.beat_in_bar();     // bottom row: 1–4 beats
    // When we are master the lit beat cell is orange, else blue (matches the
    // unit); the bar row is always the calmer blue.
    let beat_lit = if snap.master { ORANGE } else { BLUE };

    for i in 0..4u8 {
        let x = r.min.x + i as f32 * (cell_w + gap);
        let top = Rect::from_min_size(Pos2::new(x, r.min.y),               Vec2::new(cell_w, row_h));
        let bot = Rect::from_min_size(Pos2::new(x, r.min.y + row_h + gap), Vec2::new(cell_w, row_h));
        // Top: bar within phrase.
        if bar == Some(i + 1) { p.rect_filled(top, 1.0, BLUE); }
        else                  { p.rect_stroke(top, 1.0, Stroke::new(1.0_f32, Color32::from_rgb(0x24, 0x3a, 0x5c))); }
        // Bottom: beat within bar.
        if beat == Some(i + 1) { p.rect_filled(bot, 1.0, beat_lit); }
        else                   { p.rect_stroke(bot, 1.0, Stroke::new(1.0_f32, BLUE)); }
    }
}

/// Alignment view: `MASTER PLAYER [n]` tag, then two rows of beat ticks —
/// the master's grid above, ours below — scrolling under a fixed white
/// playhead.  Phase offset between the decks reads as horizontal displacement.
fn draw_phase_ticks(ui: &Ui, snap: &DeckSnapshot, r: Rect, h: f32) {
    let p = ui.painter();
    // "MASTER PLAYER" tag + number at the left — but only when following ANOTHER
    // deck.  When we are the master the XDJ hides this label entirely (you are
    // the reference; there is no other player to name).
    let tag_w = h * 0.115;
    if !snap.master {
        text(ui, Pos2::new(r.min.x, r.min.y + h * 0.012), Align2::LEFT_CENTER, "MASTER", h * 0.016, TEXT);
        text(ui, Pos2::new(r.min.x, r.min.y + h * 0.032), Align2::LEFT_CENTER, "PLAYER", h * 0.016, TEXT);
        let nb = Rect::from_min_size(Pos2::new(r.min.x + h * 0.070, r.min.y + h * 0.010), Vec2::new(h * 0.028, h * 0.028));
        let master_txt = if snap.master_player > 0 { snap.master_player.to_string() } else { "-".into() };
        p.rect_filled(nb, 1.0, GOLD);
        text(ui, nb.center(), Align2::CENTER_CENTER, master_txt, h * 0.018, Color32::BLACK);
    }

    // Tick rows.
    let x0 = r.min.x + tag_w;
    let w  = r.max.x - x0;
    let beats_visible = 8.0;
    let beat_px = w / beats_visible;
    let cx = x0 + w * 0.5;
    // Two tick rows.  Top = the remote/master deck; bottom = this (local)
    // deck.  Each row's tall "one" (downbeat) tick comes from *that deck's own*
    // beat-in-bar — the top row from the master's beat packets, the bottom from
    // our grid — so the downbeat marker stays put instead of dancing (it used
    // to derive both from our beat count while the master row scrolled on the
    // master's phase).
    let master_bib = if snap.beat2_beat_in_bar > 0 { snap.beat2_beat_in_bar as i32 } else { 1 };
    let our_bib    = snap.beat_in_bar().unwrap_or(1) as i32;
    // Top row = the master deck's grid; bottom = ours.  When WE are master
    // there is no external master to plot, so the top row's phase is None and
    // it renders as a flat baseline (no ticks) — matching the XDJ, which flattens
    // that grid when it holds master rather than tracking a follower's beats.
    let rows = [
        (r.min.y + r.height() * 0.30, (!snap.master && snap.beat2_bpm > 0.0).then_some(snap.beat2_phase_beats), master_bib, ORANGE),
        (r.min.y + r.height() * 0.78, snap.beat_phase(), our_bib, BLUE),
    ];
    for (y, phase, row_bib, bar_col) in rows {
        p.line_segment([Pos2::new(x0, y), Pos2::new(r.max.x, y)], Stroke::new(1.0_f32, FAINT));
        let Some(ph) = phase else { continue };
        for i in -4..=4i32 {
            let x = cx + (i as f32 - ph) * beat_px;
            if x < x0 || x > r.max.x { continue; }
            // The tick at offset i is a downbeat when this deck's beat-in-bar
            // there is 1.
            let is_bar = (i + row_bib - 1).rem_euclid(4) == 0;
            let len = if is_bar { h * 0.020 } else { h * 0.011 };
            let col = if is_bar { bar_col } else { DIM };
            p.line_segment([Pos2::new(x, y - len), Pos2::new(x, y)], Stroke::new(1.5_f32, col));
        }
    }
    // Playhead.
    p.line_segment([Pos2::new(cx, r.min.y), Pos2::new(cx, r.max.y)], Stroke::new(1.5_f32, TEXT));
}

// ── Enlarged waveform: zoom by wheel; and the column to its right ────────────

/// Source samples (interleaved) that `dx` points of enlarged-waveform drag
/// stand for, at `cols_visible` columns of `HOP_SIZE` frames across `width`
/// points.  Signed like `dx`.
pub fn wave_drag_samples(dx: f32, cols_visible: f32, width: f32, channels: u8) -> i64 {
    let per_pt = cols_visible as f64 * opendeck_analysis::waveform::HOP_SIZE as f64 * channels as f64 / width.max(1.0) as f64;
    (dx as f64 * per_pt).round() as i64
}

/// A finger on the enlarged waveform: grabbed once it has moved sideways.
#[derive(Clone, Copy, Default)]
struct WaveGrab { grabbed: bool, dx: f32, dy: f32 }

fn draw_wave_area(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    wave_touch(ui, snap, lay.wave, out);
    zoom_pill(ui, snap, lay, h, out);
}

/// Points of scrolling per row: a mouse wheel's notch moves about a row,
/// and a trackpad's stream of small scrolls adds up to rows.
const WHEEL_ROW_PT: f32 = 40.0;

/// The mouse wheel or trackpad over a list screen (`rect`: SOURCE, BROWSE,
/// TAG LIST, MENU) turns the browse knob: a row a step, down when scrolling
/// down. What is left of a step carries over to the next frame.
pub(crate) fn wheel_browse(ui: &Ui, rect: Rect, out: &mut Vec<Event>) {
    let key = Id::new("wheel-browse");
    let mut acc: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
    if !ui.rect_contains_pointer(rect) { acc = 0.0; } else {
        acc -= ui.input(|i| i.raw_scroll_delta.y);   // scrolling down is negative
        let steps = (acc / WHEEL_ROW_PT).trunc();
        if steps != 0.0 {
            acc -= steps * WHEEL_ROW_PT;
            out.push(Event::Deck(ControlEvent::BrowseEncoderDelta { delta: (steps as i32).clamp(-20, 20) }));
        }
    }
    ui.data_mut(|d| d.insert_temp(key, acc));
}

/// Touch on the enlarged waveform at `rect` (any skin): the wheel zooms, and a
/// sideways drag jogs.
pub(crate) fn wave_touch(ui: &Ui, snap: &DeckSnapshot, rect: Rect, out: &mut Vec<Event>) {
    // Wheel over the waveform zooms, standing in for the rotary selector.
    // Drag-only sensing so a finger registers the moment it lands.
    let wave = ui.interact(rect, Id::new("wave"), Sense::drag());
    if wave.hovered() {
        let dy = ui.input(|i| i.raw_scroll_delta.y);
        if dy.abs() > 0.0 {
            out.push(Event::Ui(UiEvent::ZoomStep(if dy > 0.0 { -1 } else { 1 })));
        }
    }

    // Touch-to-jog on the enlarged waveform (an OpenDeck extension; the unit's
    // enlarged waveform is not draggable).  The transport is held only once
    // the finger has clearly moved SIDEWAYS — a tap, or the first finger of
    // the phone's vertical page swipe, must not hold it (a hold-and-resume on
    // a tap is an audible gap).  From then on every point of movement seeks
    // by the samples it spans at the current zoom; lifting resumes.  A second
    // finger (page swipe) releases the grab at once.
    const GRAB_PT: f32 = 6.0;
    let key = Id::new("wave-grab");
    let mut g: WaveGrab = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let multi = ui.input(|i| i.multi_touch().is_some());
    if wave.drag_started() { g = WaveGrab::default(); }
    if wave.dragged() && !multi {
        let d = wave.drag_delta();
        if !g.grabbed {
            g.dx += d.x; g.dy += d.y;
            if g.dx.abs() >= GRAB_PT && g.dx.abs() > g.dy.abs() * 1.5 {
                g.grabbed = true;
                out.push(Event::Deck(ControlEvent::WaveTouch { touched: true }));
                out.push(Event::Deck(ControlEvent::WaveDrag { samples: wave_drag_samples(g.dx, snap.cols_visible, rect.width(), snap.channels) }));
            }
        } else if d.x != 0.0 {
            out.push(Event::Deck(ControlEvent::WaveDrag { samples: wave_drag_samples(d.x, snap.cols_visible, rect.width(), snap.channels) }));
        }
    }
    if g.grabbed && (wave.drag_stopped() || multi) {
        g = WaveGrab::default();
        out.push(Event::Deck(ControlEvent::WaveTouch { touched: false }));
    }
    ui.data_mut(|d| d.insert_temp(key, g));
}

fn zoom_pill(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    // ZOOM – GRID pill: one key, as on the unit — a tap anywhere on it flips
    // what the browse knob does (zoom the waveform / slide the grid).
    let z = lay.zoom;
    let mid = z.center().x;
    let zl = Rect::from_min_max(z.min, Pos2::new(mid, z.max.y));
    let zr = Rect::from_min_max(Pos2::new(mid, z.min.y), z.max);
    let (flip, _) = tap(ui, z, "zoom-grid");
    if flip { out.push(Event::Ui(UiEvent::ZoomGridMode)); }
    let p = ui.painter();
    let (zc, gc) = if snap.zoom_grid_mode { (KEY_LO, BLUE) } else { (BLUE, KEY_LO) };
    p.rect_filled(zl, 2.0, zc);
    p.rect_filled(zr, 2.0, gc);
    text(ui, Pos2::new(z.min.x + z.width() * 0.25, z.center().y), Align2::CENTER_CENTER, "ZOOM", h * 0.018, if snap.zoom_grid_mode { DIM } else { TEXT });
    text(ui, Pos2::new(z.min.x + z.width() * 0.75, z.center().y), Align2::CENTER_CENTER, "– GRID", h * 0.018, if snap.zoom_grid_mode { TEXT } else { DIM });
}

/// The right-column CUE/LOOP (DELETE / MEMORY) and CALL (◀ / ▶) keys.  Drawn
/// in every screen mode — the unit keeps them up in BROWSE, INFO and PERFORM.
fn draw_cue_call_keys(ui: &Ui, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    let half = |r: Rect, i: usize| {
        let w = (r.width() - 2.0) / 2.0;
        Rect::from_min_size(Pos2::new(r.min.x + i as f32 * (w + 2.0), r.min.y), Vec2::new(w, r.height()))
    };
    // Memory points: MEMORY stores the cue, DELETE removes the one at the cue,
    // CALL ◀▶ steps to the previous / next point and cues there.
    bracket_caption(ui, lay.cueloop, "CUE / LOOP", h);
    if key(ui, half(lay.cueloop, 0), "cue-delete", "DELETE", "", h, None) {
        out.push(Event::Deck(ControlEvent::MemoryCueDelete));
    }
    if key(ui, half(lay.cueloop, 1), "cue-memory", "MEMORY", "", h, None) {
        out.push(Event::Deck(ControlEvent::MemoryCueSet));
    }

    bracket_caption(ui, lay.call, "CALL", h);
    if key(ui, half(lay.call, 0), "call-prev", "◀", "", h, None) {
        out.push(Event::Deck(ControlEvent::MemoryCueCall { next: false }));
    }
    if key(ui, half(lay.call, 1), "call-next", "▶", "", h, None) {
        out.push(Event::Deck(ControlEvent::MemoryCueCall { next: true }));
    }
}

// ── Info row ──────────────────────────────────────────────────────────────────

fn draw_info(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    let big = h * 0.085;
    let cap = h * 0.019;
    let base_y = |r: Rect| r.max.y - h * 0.010;   // baseline the big readouts share

    // TRACK
    let t = lay.track;
    // Play mode, as the XDJ shows it here: SINGLE = stop at end of track,
    // CONTINUE = roll on to the next in the list.  freedj plays one loaded track
    // and stops, so it's SINGLE (revisit if auto-continue is ever added).  The
    // number is the track's position in the browsed list (placeholder for now).
    text(ui, Pos2::new(t.min.x, t.min.y + h * 0.006), Align2::LEFT_TOP, "SINGLE", cap, TEXT);
    text(ui, Pos2::new(t.min.x, base_y(t)), Align2::LEFT_BOTTOM, "01", big, TEXT);

    // A.CUE — shown only while AUTO CUE is on (on by default on the unit).
    if snap.auto_cue {
        let a = lay.acue;
        ui.painter().rect_stroke(a, 2.0, Stroke::new(1.0_f32, TEXT));
        text(ui, a.center(), Align2::CENTER_CENTER, "A.CUE", h * 0.018, TEXT);
    }

    // Time: tap toggles TIME / REMAIN (a hard button on the unit; handy here).
    let tm = lay.time;
    let (time_tap, _) = tap(ui, tm, "time");
    if time_tap { out.push(Event::Ui(UiEvent::TimeMode)); }
    let shown = if snap.remain_mode { snap.remaining_secs() } else { snap.elapsed_secs() };
    text(ui, Pos2::new(tm.center().x, tm.min.y + h * 0.006), Align2::CENTER_TOP,
         if snap.quantize { "QUANTIZE : 1" } else { "QUANTIZE : –" }, cap, ORANGE);
    if snap.remain_mode {
        text(ui, Pos2::new(tm.min.x, tm.min.y + h * 0.006), Align2::LEFT_TOP, "REMAIN", cap, TEXT);
    }
    text(ui, Pos2::new(tm.center().x, base_y(tm)), Align2::CENTER_BOTTOM, fmt_time(shown), big, TEXT);

    // TEMPO caption + MT pill (tap toggles master tempo), then the percentage.
    let te = lay.tempo;
    text(ui, Pos2::new(te.min.x, te.min.y + h * 0.006), Align2::LEFT_TOP, "TEMPO", cap, TEXT);
    let mt = Rect::from_min_size(Pos2::new(te.min.x + h * 0.075, te.min.y + h * 0.004), Vec2::new(h * 0.042, h * 0.026));
    let (mt_tap, _) = tap(ui, mt, "mt");
    if mt_tap { out.push(Event::Deck(ControlEvent::KeyLockToggle)); }
    if snap.key_lock {
        ui.painter().rect_filled(mt, 2.0, RED);
        text(ui, mt.center(), Align2::CENTER_CENTER, "MT", h * 0.018, TEXT);
    } else {
        ui.painter().rect_stroke(mt, 2.0, Stroke::new(1.0_f32, FAINT));
        text(ui, mt.center(), Align2::CENTER_CENTER, "MT", h * 0.018, FAINT);
    }
    let v = snap.tempo_percent();
    let s = if v.abs() < 0.005 { "0.00".to_string() } else { format!("{:+.2}", v) };
    text(ui, Pos2::new(te.max.x - h * 0.030, base_y(te)), Align2::RIGHT_BOTTOM, s, big, TEXT);
    text(ui, Pos2::new(te.max.x, base_y(te) - h * 0.008), Align2::RIGHT_BOTTOM, "%", h * 0.034, TEXT);

    if key(ui, lay.sync, "sync", "SYNC", "INST.D.", h, snap.sync.then_some(BLUE)) {
        out.push(Event::Deck(ControlEvent::SyncToggle));
    }
    if key(ui, lay.master, "master", "MASTER", "", h, snap.master.then_some(GOLD)) {
        out.push(Event::Deck(ControlEvent::MasterRequest));
    }
}

// ── Bottom row ────────────────────────────────────────────────────────────────

/// Needle search on the overview at `ov` (any skin): press or drag anywhere
/// jumps there, as the unit does on its playing-address bar. A faint hover
/// line shows where a tap would land.
pub(crate) fn needle_touch(ui: &Ui, ov: Rect, out: &mut Vec<Event>) {
    let resp = ui.interact(ov, Id::new("needle"), Sense::click_and_drag());
    if resp.is_pointer_button_down_on() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let x = ((pos.x - ov.min.x) / ov.width()).clamp(0.0, 1.0);
            out.push(Event::Deck(ControlEvent::NeedleSearch { position: x }));
        }
    }
    if let (true, Some(pos)) = (resp.hovered(), resp.hover_pos()) {
        ui.painter().line_segment([Pos2::new(pos.x, ov.min.y), Pos2::new(pos.x, ov.max.y)], Stroke::new(1.0_f32, FAINT));
    }
}

fn draw_bottom(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, h: f32, out: &mut Vec<Event>) {
    let ov = lay.overview;
    needle_touch(ui, ov, out);
    let p = ui.painter();

    // NEEDLE SEARCH bar under the overview.
    let n = lay.needle;
    p.rect_filled(n, 1.0, KEY_LO);
    text(ui, n.center(), Align2::CENTER_CENTER, if snap.linked { "NEEDLE COUNTDOWN" } else { "NEEDLE SEARCH" }, h * 0.018, TEXT);
    // Memory points: one triangle per point under the overview at its position
    // on the playing-address bar, as on the unit.  The one the deck is cued at
    // is drawn brighter so DELETE's target is obvious.
    let y = ov.max.y + h * 0.010;
    let total = snap.total_samples.max(1) as f32;
    let tol = snap.channels as u64 * 64;
    for &m in snap.memory_cues {
        let x = ov.min.x + 3.0 + (m as f32 / total) * (ov.width() - 6.0);
        let at_cue = m.abs_diff(snap.cue_point) <= tol;
        let col = if at_cue { ORANGE } else { tint(ORANGE, 150) };
        p.add(egui::Shape::convex_polygon(
            vec![Pos2::new(x - 4.0, y + 4.0), Pos2::new(x + 4.0, y + 4.0), Pos2::new(x, y - 3.0)],
            col, Stroke::NONE));
    }
    // Hot cues: green, hanging from the overview's top edge (memory points sit
    // below it), lettered so they map to the PERFORM pads.
    let ty = ov.min.y - h * 0.004;
    let pad_green = Color32::from_rgb(0x3c, 0xc8, 0x50);
    for (i, c) in snap.hot_cues.iter().enumerate() {
        if let Some(pos) = c {
            let x = ov.min.x + 3.0 + (*pos as f32 / total) * (ov.width() - 6.0);
            p.add(egui::Shape::convex_polygon(
                vec![Pos2::new(x - 4.0, ty - 4.0), Pos2::new(x + 4.0, ty - 4.0), Pos2::new(x, ty + 3.0)],
                snap.hot_color(i, pad_green), Stroke::NONE));
            text(ui, Pos2::new(x, ty - h * 0.014), Align2::CENTER_CENTER, (b'A' + i as u8) as char, h * 0.014, snap.hot_color(i, pad_green));
        }
    }

    // ±range badge.
    let rg = lay.range;
    p.rect_filled(rg, 2.0, RED);
    text(ui, rg.center(), Align2::CENTER_CENTER, crate::settings::Settings::range_label(snap.tempo_range), h * 0.024, TEXT);

    // BPM box: dark face, big integer part, smaller fraction, "BPM" caption.
    let b = lay.bpm;
    p.rect_filled(b, 2.0, if snap.master { GOLD } else { KEY_LO });
    let ink = if snap.master { Color32::BLACK } else { TEXT };
    let (txt, col) = match (snap.bpm(), snap.beat_grid) {
        (Some(v), Some(g)) => (format!("{:.1}", v), if snap.master { Color32::BLACK } else if g.confidence >= 0.7 { TEXT } else { ORANGE }),
        _ => ("---.-".into(), DIM),
    };
    let dot = txt.find('.').unwrap_or(txt.len());
    let (ip, fp) = txt.split_at(dot);
    let base = b.max.y - h * 0.030;
    let ip_size = h * 0.060;
    text(ui, Pos2::new(b.min.x + h * 0.012, base), Align2::LEFT_BOTTOM, ip, ip_size, col);
    text(ui, Pos2::new(b.min.x + h * 0.012 + ip.len() as f32 * ip_size * 0.56, base), Align2::LEFT_BOTTOM, fp, h * 0.040, col);
    text(ui, Pos2::new(b.max.x - h * 0.010, b.max.y - h * 0.008), Align2::RIGHT_BOTTOM, if snap.master { "MASTER" } else { "BPM" }, h * 0.018, ink);
}

#[cfg(test)]
mod second_touch_tests {
    use super::*;
    use egui::{Event as E, RawInput, TouchDeviceId, TouchId, TouchPhase as P};

    const PLAY: Rect = Rect { min: Pos2::new(100.0, 100.0), max: Pos2::new(160.0, 160.0) };
    const CUE:  Rect = Rect { min: Pos2::new(100.0, 200.0), max: Pos2::new(160.0, 260.0) };

    fn touch(id: u64, phase: P, x: f32, y: f32) -> E {
        E::Touch { device_id: TouchDeviceId(0), id: TouchId(id), phase, pos: Pos2::new(x, y), force: None }
    }

    thread_local! { static PLAY_ON_PRESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

    /// One frame: feed `events`, run the helper, return what it saw.
    fn frame(ctx: &egui::Context, events: Vec<E>) -> Vec<SecondTouch> {
        let mut got = Vec::new();
        let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| { got = second_touches(ui, &[(PLAY, PLAY_ON_PRESS.with(|c| c.get())), (CUE, true)]); });
        });
        got
    }

    #[test]
    fn second_finger_taps_play_while_first_holds_cue() {
        let ctx = egui::Context::default();
        let f = frame(&ctx, vec![touch(1, P::Start, 130.0, 230.0)]);       // finger 1 lands on CUE: it is the pointer
        assert_eq!(f, vec![SecondTouch::default(); 2]);
        let f = frame(&ctx, vec![touch(2, P::Start, 130.0, 130.0)]);       // finger 2 lands on PLAY (tap mode: nothing held)
        assert!(!f[0].pressed && f[0].down && !f[0].tapped);
        let f = frame(&ctx, vec![touch(2, P::End, 132.0, 131.0)]);         // …and lifts: a tap
        assert!(f[0].released && f[0].tapped && !f[0].down);
        let f = frame(&ctx, vec![touch(1, P::End, 130.0, 230.0)]);         // finger 1 lifts: nothing reported (it was the pointer)
        assert_eq!(f, vec![SecondTouch::default(); 2]);
        let f = frame(&ctx, vec![touch(3, P::Start, 130.0, 130.0)]);       // next finger is the pointer again
        assert_eq!(f, vec![SecondTouch::default(); 2]);
    }

    /// The deck move: hold CUE, hold PLAY (latches on the press), release
    /// CUE, release PLAY.  The PLAY finger's lift must NOT be a second tap,
    /// even though CUE — the reason it acted on the press — is gone by then.
    #[test]
    fn a_play_finger_that_acted_on_press_is_spent_on_lift() {
        let ctx = egui::Context::default();
        frame(&ctx, vec![touch(1, P::Start, 130.0, 230.0)]);              // CUE held (pointer)
        PLAY_ON_PRESS.with(|c| c.set(true));                              // …so PLAY acts on press
        let f = frame(&ctx, vec![touch(2, P::Start, 130.0, 130.0)]);
        assert!(f[0].pressed && !f[0].tapped);
        frame(&ctx, vec![touch(1, P::End, 130.0, 230.0)]);                // CUE released first
        PLAY_ON_PRESS.with(|c| c.set(false));                             // nothing held any more
        let f = frame(&ctx, vec![touch(2, P::End, 131.0, 131.0)]);        // PLAY lifts
        assert!(f[0].released && !f[0].tapped && !f[0].pressed, "{f:?}");
    }

    #[test]
    fn a_swiping_second_finger_is_not_a_play_tap() {
        let ctx = egui::Context::default();
        frame(&ctx, vec![touch(1, P::Start, 300.0, 300.0)]);
        let f = frame(&ctx, vec![touch(2, P::Start, 130.0, 130.0), touch(2, P::Move, 130.0, 60.0)]);
        assert!(f[0].down && !f[0].pressed);
        let f = frame(&ctx, vec![touch(2, P::End, 130.0, 20.0)]);
        assert!(f[0].released && !f[0].tapped);
    }

    #[test]
    fn second_finger_on_cue_reports_press_and_release() {
        let ctx = egui::Context::default();
        frame(&ctx, vec![touch(1, P::Start, 400.0, 250.0)]);              // finger 1 on the platter, say
        let f = frame(&ctx, vec![touch(2, P::Start, 130.0, 230.0)]);
        assert!(f[1].pressed && f[1].down && !f[0].pressed);
        let f = frame(&ctx, vec![touch(2, P::Cancel, 130.0, 230.0)]);
        assert!(f[1].released && !f[1].tapped);
    }
}

#[cfg(test)]
mod wave_drag_tests {
    use super::*;

    #[test]
    fn a_full_width_drag_spans_the_visible_columns() {
        // 600 columns × 512 frames × 2 ch across 700 pt: the whole width is
        // exactly the visible audio, and a point is 1/700 of it.
        let all = 600.0 * 512.0 * 2.0;
        assert_eq!(wave_drag_samples(700.0, 600.0, 700.0, 2), all as i64);
        assert_eq!(wave_drag_samples(-1.0, 600.0, 700.0, 2), -(all / 700.0_f64).round() as i64);
        // Zooming in (fewer columns visible) makes a point worth less audio.
        assert!(wave_drag_samples(10.0, 300.0, 700.0, 2) < wave_drag_samples(10.0, 600.0, 700.0, 2));
    }
}

#[cfg(test)]
mod jog_fader_tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    /// A quarter turn clockwise (on screen, y down) is +π/2 at any radius;
    /// across the ±π seam it stays a small turn; the middle is ignored.
    #[test]
    fn jog_turn_follows_the_finger_round_the_centre() {
        let c = Pos2::new(100.0, 100.0);
        let t = jog_turn(c, 80.0, Pos2::new(160.0, 100.0), Pos2::new(100.0, 160.0)).unwrap();
        assert!((t - FRAC_PI_2).abs() < 1e-4, "{t}");
        let t = jog_turn(c, 80.0, Pos2::new(130.0, 100.0), Pos2::new(100.0, 130.0)).unwrap();
        assert!((t - FRAC_PI_2).abs() < 1e-4, "radius does not matter: {t}");
        let t = jog_turn(c, 80.0, Pos2::new(40.0, 101.0), Pos2::new(40.0, 99.0)).unwrap();
        assert!(t.abs() < 0.1, "across the seam: {t}");
        assert!(jog_turn(c, 80.0, Pos2::new(101.0, 100.0), Pos2::new(100.0, 105.0)).is_none());
        // A sideways swipe through the top of the platter still turns it.
        let t = jog_turn(c, 80.0, Pos2::new(90.0, 40.0), Pos2::new(110.0, 40.0)).unwrap();
        assert!(t > 0.0);
    }

    /// The fader reaches both ends from a grab anywhere and never jumps.
    #[test]
    fn fader_drag_is_relative_and_reaches_the_ends() {
        assert_eq!(fader_drag(0.5, 200.0, 200.0, 400.0), 0.5);
        assert_eq!(fader_drag(0.5, 200.0, 100.0, 400.0), 0.75);
        assert_eq!(fader_drag(0.9, 10.0, -300.0, 400.0), 1.0);
        assert_eq!(fader_drag(0.1, 390.0, 800.0, 400.0), 0.0);
    }

    /// The fader's touch area, overhang included, takes no other control's
    /// spot in any XDJ faceplate.
    #[test]
    fn fader_touch_stays_clear_of_other_controls() {
        let ins = (0.0, 0.0, 0.0, 0.0);
        let faces = [
            ("landscape", faceplate_layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 1000.0))).1),
            ("portrait", portrait_layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1032.0, 1376.0))).1),
            ("phone", phone_controls_layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(932.0, 430.0)), ins).0),
        ];
        for (name, f) in faces {
            let t = fader_touch(f.fader, &[f.mt]);
            let mut others = vec![("jog", f.jog), ("play", f.play), ("cue", f.cue), ("mt", f.mt)];
            for (n, r) in [("loop_in", f.loop_in), ("loop_out", f.loop_out), ("reloop", f.reloop), ("browse", f.browse),
                           ("time", f.time_mode), ("auto_cue", f.auto_cue), ("tag", f.tag_track), ("back", f.back), ("jog_mode", f.jog_mode)] {
                if let Some(r) = r { others.push((n, r)); }
            }
            for (n, r) in others {
                let o = t.intersect(r);
                assert!(!(t.intersects(r) && o.area() > 1.0), "{name}: fader touch overlaps {n}");
            }
        }
    }
}

#[cfg(test)]
mod jog_touch_tests {
    use super::*;
    use egui::{Event as E, PointerButton, RawInput};

    /// A finger circling the platter clockwise sends forward jog moves and
    /// turns the drawn platter; counter-clockwise sends them backward.
    #[test]
    fn circling_the_platter_turns_it() {
        let base = Rect::from_min_size(Pos2::ZERO, Vec2::new(1032.0, 1376.0));
        let (_, f) = portrait_layout(base);
        let ctx = egui::Context::default();
        let tags = opendeck_decode::TrackTags::default();
        let snap = crate::snapshot::DeckSnapshot::test(&tags);
        let mut chrome = crate::chrome::ChromeCache::default();
        let c = f.jog.center();
        let rad = f.jog.width() * 0.35;
        let at = |deg: f32| c + Vec2::angled(deg.to_radians()) * rad;
        let mut run = |events: Vec<E>| {
            let mut out = Vec::new();
            let _ = ctx.run(RawInput { events, screen_rect: Some(base), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none())
                    .show(ctx, |ui| draw_faceplate(ui, ctx, &snap, &f, false, &mut chrome, &mut out));
            });
            out
        };
        let btn = |pos, pressed| E::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let sweep = |run: &mut dyn FnMut(Vec<E>) -> Vec<Event>, from: f32, step: f32| {
            run(vec![E::PointerMoved(at(from))]);
            let mut total = 0;
            for e in run(vec![btn(at(from), true)]) { if let Event::Deck(ControlEvent::JogDelta { delta, .. }) = e { total += delta; } }
            for i in 1..=30 {
                for e in run(vec![E::PointerMoved(at(from + step * i as f32))]) {
                    if let Event::Deck(ControlEvent::JogDelta { delta, .. }) = e { total += delta; }
                }
            }
            run(vec![btn(at(from + step * 30.0), false)]);
            total
        };
        let fwd = sweep(&mut run, 0.0, 6.0);     // +180° on screen = clockwise
        let angle: f32 = ctx.data(|d| d.get_temp(Id::new("fp-jog-angle"))).unwrap_or(0.0);
        assert!(fwd > 0, "clockwise goes forward: {fwd}");
        assert!(angle > 2.0, "the platter turned: {angle}");
        let back = sweep(&mut run, 180.0, -6.0);
        assert!(back < 0, "counter-clockwise goes back: {back}");
    }
}

#[cfg(test)]
mod stem_touch_tests {
    use super::*;
    use egui::{Event as E, PointerButton, RawInput};

    /// Feed pointer events to `stem_touch` over a 200×60 control, one frame
    /// per event list, carrying the level across frames as the deck would.
    fn drive(frames: Vec<Vec<E>>, mut gain: f32, horizontal: bool, toggles: bool, enabled: bool) -> (f32, usize) {
        let ctx = egui::Context::default();
        let r = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 60.0));
        let mut changes = 0;
        for events in frames {
            let _ = ctx.run(RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(500.0))), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    if let Some(g) = stem_touch(ui, r, "t", gain, horizontal, toggles, enabled) { gain = g; changes += 1; }
                });
            });
        }
        (gain, changes)
    }

    fn btn(at: Pos2, pressed: bool) -> E {
        E::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn tap() -> Vec<Vec<E>> {
        let at = Pos2::new(200.0, 130.0);
        vec![vec![E::PointerMoved(at)], vec![btn(at, true)], vec![btn(at, false)], vec![]]
    }

    #[test]
    fn a_tap_toggles_full_and_off() {
        assert_eq!(drive(tap(), 1.0, true, true, true), (0.0, 1));
        assert_eq!(drive(tap(), 0.0, true, true, true), (1.0, 1));
        assert_eq!(drive(tap(), 0.4, true, true, true).0, 0.0, "a partial level taps to off");
    }

    #[test]
    fn inert_while_stems_are_not_ready_or_taps_are_off() {
        assert_eq!(drive(tap(), 1.0, true, true, false), (1.0, 0));
        assert_eq!(drive(tap(), 1.0, true, false, true), (1.0, 0), "VOLUME mode: a tap does nothing");
    }

    #[test]
    fn a_drag_moves_the_level_from_where_it_is() {
        // Right by 60 points across a 200-point control from 0.5: about
        // +0.3, less the few points of slop.  No toggle on release.
        let mut f = vec![vec![E::PointerMoved(Pos2::new(150.0, 130.0))], vec![btn(Pos2::new(150.0, 130.0), true)]];
        for x in (155..=210).step_by(5) { f.push(vec![E::PointerMoved(Pos2::new(x as f32, 130.0))]); }
        f.push(vec![btn(Pos2::new(210.0, 130.0), false)]);
        f.push(vec![]);
        let (g, _) = drive(f.clone(), 0.5, true, true, true);
        assert!((0.74..=0.81).contains(&g), "{g}");
        // Vertical control: dragging right does little; dragging up raises it.
        let mut up = vec![vec![E::PointerMoved(Pos2::new(200.0, 150.0))], vec![btn(Pos2::new(200.0, 150.0), true)]];
        for y in (110..=145).rev().step_by(5) { up.push(vec![E::PointerMoved(Pos2::new(200.0, y as f32))]); }
        up.push(vec![btn(Pos2::new(200.0, 110.0), false)]);
        let (g, _) = drive(up, 0.2, false, true, true);
        assert!(g > 0.5 && g < 0.7, "{g}");
    }
}

#[cfg(test)]
mod tap_tests {
    use super::*;
    use egui::{Event as E, PointerButton, RawInput, TouchDeviceId, TouchId, TouchPhase};

    /// Runs frames over one key and counts its taps.
    struct Rig { ctx: egui::Context, r: Rect }
    impl Rig {
        fn new() -> Rig { Rig { ctx: egui::Context::default(), r: Rect::from_min_size(Pos2::new(100.0, 100.0), egui::vec2(120.0, 60.0)) } }
        fn frame(&self, events: Vec<E>) -> bool {
            let mut hit = false;
            let r = self.r;
            let _ = self.ctx.run(RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| hit = tap(ui, r, "key").0);
            });
            hit
        }
        /// Press at `from`, move to `to`, lift there: was it a tap?
        fn press_move_lift(&self, from: Pos2, to: Pos2) -> bool {
            let btn = |pos, pressed| E::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            let mut hit = self.frame(vec![E::PointerMoved(from)]);
            hit |= self.frame(vec![btn(from, true)]);
            hit |= self.frame(vec![E::PointerMoved(to)]);
            hit |= self.frame(vec![btn(to, false)]);
            hit | self.frame(vec![E::PointerGone])
        }
    }

    #[test]
    fn a_wobbly_tap_counts_a_slide_off_does_not() {
        let k = Rig::new();
        let c = k.r.center();
        assert!(k.press_move_lift(c, c), "a still tap");
        assert!(k.press_move_lift(c, c + egui::vec2(15.0, 8.0)), "a finger that wobbles 17 points still taps");
        assert!(!k.press_move_lift(c, c + egui::vec2(200.0, 0.0)), "sliding off the key is not a tap");
        assert!(!k.press_move_lift(c + egui::vec2(-50.0, 0.0), c + egui::vec2(50.0, 0.0)), "a long drag across it is not a tap");
    }

    #[test]
    fn a_quick_tap_and_a_second_finger_count() {
        let k = Rig::new();
        let c = k.r.center();
        let btn = |pressed| E::PointerButton { pos: c, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let quick = k.frame(vec![E::PointerMoved(c), btn(true), btn(false)]) | k.frame(vec![E::PointerGone]);
        assert!(quick, "press and lift in one frame");

        let touch = |id: u64, phase, pos| E::Touch { device_id: TouchDeviceId(0), id: TouchId(id), phase, pos, force: None };
        assert!(!k.frame(vec![touch(1, TouchPhase::Start, Pos2::new(5.0, 5.0))]));
        assert!(!k.frame(vec![touch(2, TouchPhase::Start, c)]));
        assert!(k.frame(vec![touch(2, TouchPhase::End, c)]), "a second finger, the first held elsewhere");
    }
}
