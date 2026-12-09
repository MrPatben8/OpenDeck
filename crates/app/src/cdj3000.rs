//! CDJ-3000 skin: the Pioneer CDJ-3000's player screens, as the second deck
//! UI beside the XDJ-1000MK2 one in `screen.rs` (`Settings::skin`).
//!
//! Regions are measured in pixels off 1280×720 captures of the unit's player
//! screen (cdj3k-emu `lcd main`, SOURCE → USB; kept locally under
//! `reference/pioneer/cdj3000-emu/`, not in git) and drawn as fractions of the
//! 16:9 screen rect, so the proportions hold at any window size. Colours are
//! sampled from the same captures. Plan and gap list:
//! docs/design/cdj-3000-skin.md.
//!
//! Like `screen.rs`, this reads a [`DeckSnapshot`], holds no deck state, and
//! leaves the two shader rects (enlarged waveform, overview) unpainted. Only
//! things that are on the unit's touch screen are drawn; its hardware
//! buttons arrive as events from the surfaces, or from the faceplate drawn
//! around the screen (`cdjface.rs`).

use crate::browser::Browser;
use crate::input::{ControlEvent, Event, Screen as TopScreen, UiEvent};
use crate::screen::{MenuPage, ScreenView};
use crate::taglist::TagList;
use crate::screen::{bars_to_next, cover, fit_size, needle_touch, stem_touch, tap, wave_touch};
use crate::settings::Settings;
use crate::snapshot::{DeckSnapshot, SplitMap, StemsState, StemsView};
use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Shape, Stroke, Ui, Vec2};

/// The unit's screen: 1280×720.
pub const ASPECT: Vec2 = Vec2::new(1280.0, 720.0);

// ── Palette (sampled from the captures) ──────────────────────────────────────

const BG:          Color32 = Color32::BLACK;
const HEADER:      Color32 = Color32::from_rgb(25, 25, 25);
const SOURCE_TILE: Color32 = Color32::from_rgb(15, 50, 95);
const KEY_FACE:    Color32 = Color32::from_rgb(45, 45, 45);
const KEY_EDGE:    Color32 = Color32::from_rgb(125, 125, 125);
const TEXT:        Color32 = Color32::WHITE;
const LABEL:       Color32 = Color32::from_rgb(186, 186, 186);
const DIM:         Color32 = Color32::from_rgb(125, 125, 125);
const BOX:         Color32 = Color32::from_rgb(200, 200, 200);
const TICK:        Color32 = Color32::from_rgb(166, 166, 166);
const RED:         Color32 = Color32::from_rgb(255, 0, 0);
const ORANGE:      Color32 = Color32::from_rgb(255, 70, 25);
const ZOOM_BLUE:   Color32 = Color32::from_rgb(0, 125, 225);
const BARS_ORANGE: Color32 = Color32::from_rgb(255, 115, 0);
const BARS_BLUE:   Color32 = Color32::from_rgb(65, 166, 245);
const KEY_LIT:     Color32 = Color32::from_rgb(0, 120, 215);
const PANEL_FACE:  Color32 = Color32::from_rgb(40, 40, 40);
const PAGE2_EDGE:  Color32 = Color32::from_rgb(230, 230, 230);
/// Hot-cue flag colour for a cue with no colour of its own.
const CUE_GREEN:   Color32 = Color32::from_rgb(40, 226, 20);
/// TEMPO range badges: ±6 green, ±10 orange-red, ±16 white (WIDE is red
/// text, no badge), read off the emulated unit.
const RANGE_6:     Color32 = Color32::from_rgb(0, 255, 0);
const RANGE_16:    Color32 = Color32::WHITE;
const POPUP:       Color32 = Color32::from_rgb(26, 26, 26);
const POPUP_EDGE:  Color32 = Color32::from_rgb(170, 170, 170);
const POPUP_TEXT:  Color32 = Color32::from_rgb(200, 200, 200);

// ── Touch panels ─────────────────────────────────────────────────────────────

/// The panel the top-bar keys open under the waveform. Screen state, so it
/// lives in egui's memory, not in the deck.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Panel {
    #[default]
    None,
    BeatLoop,
    BeatJump,
    /// KEY SHIFT: − / + one semitone, the key and its offset, RESET.
    KeyShift,
    /// Stems (MENU → STEMS on): FULL MIX, TOGGLE / VOLUME, and the stems.
    Stems,
}

fn panel_id() -> Id { Id::new("cdj3k-panel") }

/// Which panel is open; `render_frame` asks before laying the screen out.
pub fn panel(ctx: &egui::Context) -> Panel {
    ctx.data(|d| d.get_temp(panel_id())).unwrap_or_default()
}

/// Dev / screenshots: `OPENDECK_CDJ_PANEL=loop|jump` opens that panel at
/// startup (INFO, BROWSE and the other screens are deck screen modes).
pub fn panel_from_env(ctx: &egui::Context) {
    let p = match std::env::var("OPENDECK_CDJ_PANEL").as_deref() {
        Ok("loop") => Panel::BeatLoop,
        Ok("jump") => Panel::BeatJump,
        Ok("key") => Panel::KeyShift,
        Ok("stems") => Panel::Stems,
        _ => return,
    };
    set_panel(ctx, p);
}

/// Open a panel from outside the screen (the faceplate's 4 / 8 loop keys).
pub(crate) fn open_panel(ctx: &egui::Context, p: Panel) { set_panel(ctx, p); }

fn set_panel(ctx: &egui::Context, p: Panel) {
    ctx.data_mut(|d| d.insert_temp(panel_id(), p));
}

/// Page 1 or 2 of a panel; each panel remembers its own, as the unit does.
fn page(ctx: &egui::Context, which: Panel) -> u8 {
    ctx.data(|d| d.get_temp(Id::new(("cdj3k-page", which as u8)))).unwrap_or(1)
}

fn set_page(ctx: &egui::Context, which: Panel, page: u8) {
    ctx.data_mut(|d| d.insert_temp(Id::new(("cdj3k-page", which as u8)), page));
}

/// BEAT LOOP lengths in beats, page 1 then page 2 (read off the unit).
const LOOP_PAGES: [[f32; 8]; 2] = [
    [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0],
    [0.75, 1.0, 1.5, 3.0, 5.0, 6.0, 7.0, 9.0],
];
/// BEAT JUMP distances, page 1 then page 2; each is a ◀ / ▶ pair.
const JUMP_PAGES: [[f32; 4]; 2] = [[0.5, 1.0, 2.0, 4.0], [8.0, 16.0, 32.0, 64.0]];

/// A beat count as the unit labels it: 1/4, 3/4, 1/2, 3/2, 4…
fn beats_label(b: f32) -> String {
    for (v, s) in [(0.25, "1/4"), (0.5, "1/2"), (0.75, "3/4"), (1.5, "3/2")] {
        if (b - v).abs() < 1e-3 { return s.into(); }
    }
    if (b - b.round()).abs() < 1e-3 { format!("{}", b.round() as i64) } else { format!("{b:.2}") }
}

// ── Artwork ──────────────────────────────────────────────────────────────────

/// Decode embedded cover art (JPEG or PNG bytes) to an egui image.
fn decode_art(mime: &str, bytes: &[u8]) -> Option<egui::ColorImage> {
    if mime.contains("png") || bytes.starts_with(b"\x89PNG") {
        let mut r = png::Decoder::new(std::io::Cursor::new(bytes));
        r.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut rd = r.read_info().ok()?;
        let mut buf = vec![0; rd.output_buffer_size()];
        let info = rd.next_frame(&mut buf).ok()?;
        let px = &buf[..info.buffer_size()];
        let (w, h) = (info.width as usize, info.height as usize);
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => px.to_vec(),
            png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => return None, // EXPAND turns these into RGB(A)
        };
        Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
    } else {
        let mut d = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
        let px = d.decode().ok()?;
        let info = d.info()?;
        let (w, h) = (info.width as usize, info.height as usize);
        match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => Some(egui::ColorImage::from_rgb([w, h], &px)),
            jpeg_decoder::PixelFormat::L8 => {
                let rgb: Vec<u8> = px.iter().flat_map(|&g| [g, g, g]).collect();
                Some(egui::ColorImage::from_rgb([w, h], &rgb))
            }
            _ => None,
        }
    }
}

/// A track's cover as a texture, decoded once per cover and kept in egui's
/// memory under `slot` (keyed by a hash of the bytes; the loaded track and the
/// BROWSE highlight each keep one). None without embedded art.
fn artwork(ctx: &egui::Context, tags: &opendeck_decode::TrackTags, slot: &str) -> Option<egui::TextureHandle> {
    use std::hash::{Hash, Hasher};
    let (mime, bytes) = tags.artwork.as_ref()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes[..bytes.len().min(4096)].hash(&mut h);
    let key = h.finish();
    let id = Id::new(("cdj3k-art", slot));
    if let Some((k, tex)) = ctx.data(|d| d.get_temp::<(u64, Option<egui::TextureHandle>)>(id)) {
        if k == key { return tex; }
    }
    let tex = decode_art(mime, bytes).map(|img| ctx.load_texture(format!("cdj3k-art-{slot}"), img, egui::TextureOptions::LINEAR));
    if tex.is_none() { log::debug!("cdj3000: cover art ({mime}, {} B) did not decode", bytes.len()); }
    ctx.data_mut(|d| d.insert_temp(id, (key, tex.clone())));
    tex
}

/// Cover art into `r`, or the record placeholder without any.
fn draw_art(ui: &Ui, ctx: &egui::Context, tags: &opendeck_decode::TrackTags, slot: &str, r: Rect) {
    let p = ui.painter();
    match artwork(ctx, tags, slot) {
        Some(tex) => {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            p.image(tex.id(), r, uv, Color32::WHITE);
        }
        None => {
            p.rect_filled(r, 0.0, Color32::from_rgb(40, 40, 40));
            p.circle_filled(r.center(), r.width() * 0.42, Color32::from_rgb(70, 70, 70));
            p.circle_filled(r.center(), r.width() * 0.08, Color32::from_rgb(15, 15, 15));
        }
    }
}

// ── Layout ───────────────────────────────────────────────────────────────────

/// Playback-screen regions in logical points.
pub struct Layout {
    pub screen:    Rect,
    // top bar
    pub header:    Rect,
    pub source:    Rect,
    pub art:       Rect,
    pub title:     Rect,
    pub track_row: Rect,
    pub info_btn:  Rect,
    pub keys:      [Rect; 3],
    /// STEMS key, left of BEAT LOOP (only with the MENU's STEMS setting on).
    pub stems_key: Rect,
    // waveform field
    pub bars:      Rect,
    /// The master's player-number badge left of the Bars rows, and the slot
    /// right of them that shows the phase meter (callout 11).
    pub master_badge: Rect,
    pub meter:     Rect,
    pub field:     Rect,
    pub ticks_top: Rect,
    pub wave:      Rect,   // enlarged waveform (shader)
    pub ticks_bot: Rect,
    pub zoom:      Rect,
    /// Loop marker (triangle) row and the "↻ n" line under it.
    pub loop_mark: Rect,
    // touch panel (when one is open)
    pub panel:     [Rect; 8],
    pub page:      Rect,
    // info block
    pub player:    Rect,
    pub track:     Rect,
    pub a_hot_cue: Rect,
    pub auto_cue:  Rect,
    pub quantize:  Rect,
    pub beat_jump: Rect,
    pub time:      Rect,
    pub tempo:     Rect,
    pub range:     Rect,
    pub bpm:       Rect,
    pub flags:     Rect,   // hot-cue letters above the overview
    pub overview:  Rect,   // overall waveform (shader)
    pub address:   Rect,   // the bar under the overview
    pub ruler:     Rect,
    pub mt:        Rect,
    pub key:       Rect,
    // list screens: the status strip along the bottom
    pub strip_overview: Rect,
}

/// Output pixels across the enlarged waveform, for the marks that scroll
/// with it.  The SDL backend scrolls the waveform in whole output pixels
/// (playhead quantised to one pixel's worth of columns); ticks drawn at the
/// exact playhead, a fraction of a pixel off it and smeared over two pixels
/// by anti-aliasing, flicker against it.  So they take the same quantised
/// playhead, sit on pixel centres and are at least one pixel wide.
#[derive(Clone, Copy)]
struct OutPx { k: f32, cols_per_px: f64 }

impl OutPx {
    fn of(ui: &Ui, wave: Rect, cols: f64) -> Self {
        let k = ui.ctx().pixels_per_point() * crate::renderer::squeeze_x();
        Self { k, cols_per_px: cols / (wave.width() * k).max(1.0) as f64 }
    }
    /// The playhead column, quantised as the waveform's scroll is.
    fn playhead(self, col: f64) -> f64 { (col / self.cols_per_px).round() * self.cols_per_px }
    /// `x` (points) moved to the centre of its output pixel.
    fn snap(self, x: f32) -> f32 { ((x * self.k).floor() + 0.5) / self.k }
    /// A line width (points) as a whole number of output pixels, at least one.
    fn width(self, w: f32) -> f32 { (w * self.k).round().max(1.0) / self.k }
}

/// Lay the playback screen out in `screen` (16:9). With a touch panel open
/// the waveform field shrinks to make room for its row of keys.
pub fn layout(screen: Rect, panel_open: bool) -> Layout {
    let (sx, sy) = (screen.width() / ASPECT.x, screen.height() / ASPECT.y);
    // Pixel coordinates on the 1280×720 unit → points in `screen`.
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Rect::from_min_max(
            Pos2::new(screen.min.x + x0 * sx, screen.min.y + y0 * sy),
            Pos2::new(screen.min.x + x1 * sx, screen.min.y + y1 * sy),
        )
    };
    Layout {
        screen,
        header:    r(0.0, 0.0, 1280.0, 90.0),
        source:    r(0.0, 0.0, 90.0, 90.0),
        art:       r(110.0, 15.0, 170.0, 75.0),
        title:     r(190.0, 4.0, 890.0, 50.0),
        track_row: r(190.0, 50.0, 890.0, 90.0),
        info_btn:  r(534.0, 56.0, 562.0, 84.0),
        keys:      [r(898.0, 0.0, 1010.0, 90.0), r(1022.0, 0.0, 1135.0, 90.0), r(1146.0, 0.0, 1260.0, 90.0)],
        stems_key: r(774.0, 0.0, 886.0, 90.0),

        bars:      r(160.0, 110.0, 340.0, 185.0),
        master_badge: r(124.0, 117.0, 145.0, 138.0),
        meter:     r(272.0, 110.0, 1008.0, 182.0),
        field:     if panel_open { r(0.0, 205.0, 1280.0, 346.0) } else { r(0.0, 205.0, 1280.0, 440.0) },
        ticks_top: r(0.0, 211.0, 1280.0, 227.0),
        wave:      if panel_open { r(0.0, 228.0, 1280.0, 318.0) } else { r(0.0, 228.0, 1280.0, 416.0) },
        ticks_bot: if panel_open { r(0.0, 322.0, 1280.0, 336.0) } else { r(0.0, 417.0, 1280.0, 433.0) },
        zoom:      if panel_open { r(1150.0, 351.0, 1206.0, 371.0) } else { r(1150.0, 445.0, 1206.0, 467.0) },
        loop_mark: if panel_open { r(0.0, 330.0, 1280.0, 374.0) } else { r(0.0, 425.0, 1280.0, 469.0) },
        panel:     std::array::from_fn(|i| { let x = 117.0 + 130.0 * i as f32; r(x, 383.0, x + 114.0, 466.0) }),
        page:      r(1175.0, 400.0, 1258.0, 447.0),

        player:    r(20.0, 488.0, 108.0, 576.0),
        track:     r(150.0, 488.0, 240.0, 576.0),
        a_hot_cue: r(283.0, 497.0, 385.0, 525.0),
        auto_cue:  r(283.0, 537.0, 385.0, 565.0),
        quantize:  r(20.0, 586.0, 108.0, 637.0),
        beat_jump: r(20.0, 647.0, 108.0, 698.0),
        time:      r(430.0, 485.0, 740.0, 580.0),
        tempo:     r(840.0, 485.0, 1035.0, 580.0),
        range:     r(947.0, 488.0, 1029.0, 512.0),
        bpm:       r(1075.0, 488.0, 1260.0, 576.0),
        flags:     r(127.0, 584.0, 1150.0, 599.0),
        overview:  r(127.0, 600.0, 1150.0, 670.0),
        address:   r(127.0, 672.0, 1150.0, 678.0),
        ruler:     r(127.0, 680.0, 1150.0, 698.0),
        mt:        r(1172.0, 594.0, 1260.0, 621.0),
        key:       r(1172.0, 630.0, 1260.0, 700.0),
        strip_overview: r(260.0, 650.0, 890.0, 690.0),
    }
}

// ── Drawing ──────────────────────────────────────────────────────────────────

/// Draw the screen for the deck's `view`. `lay` must come from [`layout`] on
/// the screen rect the shader viewports were taken from. The CDJ has no
/// PERFORM screen (its pads are hardware), so PERFORM shows playback.
#[allow(clippy::too_many_arguments)]
pub fn draw(ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, view: &ScreenView, tag_list: &TagList,
            face: Option<&crate::cdjface::CdjFace>, chrome: &mut crate::chrome::ChromeCache, out: &mut Vec<Event>) {
    egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
        // The faceplate around the screen (its buttons), or a plain
        // letterbox; then the screen's own ground, everything except the two
        // shader rects.
        let p = ui.painter();
        match face {
            Some(f) => crate::cdjface::draw(ui, ctx, snap, f, lay.screen, view, tag_list, chrome, out),
            None => {
                // A handheld's panel under the screen is the other deck's
                // waveform (the renderer's): leave it uncovered.
                let keep = ctx.data(|d| d.get_temp::<Option<Rect>>(egui::Id::new(KEEP_BELOW))).flatten().unwrap_or(lay.screen);
                for part in cover(ui.max_rect(), lay.screen, keep) { p.rect_filled(part, 0.0, BG); }
            }
        }
        for part in cover(lay.screen, lay.wave, lay.overview) {
            p.rect_filled(part, 0.0, BG);
        }
        let u = lay.screen.height() / ASPECT.y; // points per unit pixel
        // The wheel or trackpad over a list screen turns the browse knob.
        if matches!(view, ScreenView::Browse(_) | ScreenView::Source(..) | ScreenView::TagList | ScreenView::Menu(_, _, MenuPage::List)) {
            crate::screen::wheel_browse(ui, lay.screen, out);
        }
        match view {
            ScreenView::Browse(b) => return draw_browse(ui, snap, lay, b, tag_list, u, out),
            ScreenView::Source(b, cursor, loaded) => return draw_source(ui, snap, lay, b, *cursor, *loaded, u, out),
            ScreenView::TagList => return draw_tag_list(ui, snap, lay, tag_list, u, out),
            ScreenView::Menu(_, _, MenuPage::About) => return draw_about(ui, snap, lay, u, out),
            ScreenView::Menu(_, _, MenuPage::StemServer) => return draw_stem_server(ui, snap, lay, u, out),
            ScreenView::Menu(settings, cursor, MenuPage::List) => return draw_utility(ui, snap, lay, settings, *cursor, u, out),
            ScreenView::Info => draw_info(ui, ctx, snap, lay, u, out),
            ScreenView::Playback | ScreenView::Perform | ScreenView::History(..) => {
                draw_header(ui, ctx, snap, lay, u, out);
                draw_field(ui, snap, lay, u, out);
                match panel(ctx) {
                    // GRID ADJUST's keys take the panel row.
                    _ if snap.zoom_grid_mode => draw_grid_keys(ui, snap, lay, u, out),
                    Panel::BeatLoop => draw_loop_panel(ui, ctx, snap, lay, u, out),
                    Panel::BeatJump => draw_jump_panel(ui, ctx, lay, u, out),
                    Panel::KeyShift => draw_key_panel(ui, snap, lay, u, out),
                    Panel::Stems if snap.stems.state != StemsState::Off => draw_stems_panel(ui, ctx, snap, lay, u, out),
                    Panel::Stems | Panel::None => {}
                }
                if let ScreenView::History(items, cursor) = view {
                    draw_info_block(ui, snap, lay, u, out);
                    return draw_history(ui, ctx, lay, items, *cursor, u, out);
                }
            }
        }
        draw_info_block(ui, snap, lay, u, out);
    });
    if let Some(msg) = snap.notice { draw_notice(ctx, lay, msg); }
}

/// The unit's pop-up: a dark box with a light edge over the middle of the
/// screen, its lines left-aligned (measured off "No LINKED Players found.").
fn draw_notice(ctx: &egui::Context, lay: &Layout, msg: &str) {
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("cdj3k-notice")));
    let (s, u) = (lay.screen, lay.screen.height() / ASPECT.y);
    let at = |x: f32, y: f32| Pos2::new(s.min.x + x * u, s.min.y + y * u);
    let lines: Vec<&str> = msg.lines().collect();
    let h = 70.0 + 48.0 * lines.len() as f32;
    let r = Rect::from_min_max(at(200.0, 160.0), at(1080.0, 160.0 + h));
    p.rect_filled(r, 0.0, POPUP);
    p.rect_stroke(r, 0.0, Stroke::new((2.0 * u).max(1.0), POPUP_EDGE));
    for (i, l) in lines.iter().enumerate() {
        p.text(at(257.0, 160.0 + 59.0 + 48.0 * i as f32), Align2::LEFT_CENTER, *l, FontId::proportional(31.0 * u), POPUP_TEXT);
    }
}

/// Text sized in unit pixels; returns the drawn rect.
/// Where a bare screen goes in a window that is taller than 16:9 (a
/// handheld's 1:1 or 4:3 panel): the whole CDJ-3000 screen across the top at
/// the panel's width, and the rest below for `handheld_panel`.  None when
/// the window is close enough to 16:9 that the screen simply fills it.
pub fn handheld_split(win: Rect) -> Option<(Rect, Rect)> {
    let h = win.width() * ASPECT.y / ASPECT.x;
    (win.height() > h * 1.15).then(|| {
        let screen = Rect::from_min_size(win.min, egui::vec2(win.width(), h));
        (screen, Rect::from_min_max(Pos2::new(win.min.x, screen.max.y), win.max))
    })
}

/// egui temp data: the rect under a handheld's screen (`Option<Rect>`),
/// which the letterbox ground must leave to the other deck's waveform.
pub const KEEP_BELOW: &str = "cdj3000_keep_below";

/// The panel under a handheld's screen: a header row, the other deck's
/// enlarged waveform and its overview (none on a short band, the 4:3 R36S).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeerPanel { pub area: Rect, pub header: Rect, pub wave: Rect, pub overview: Rect }

pub fn peer_panel_layout(r: Rect) -> PeerPanel {
    let header_h = (r.height() * 0.2).clamp(22.0, 52.0);
    let header = Rect::from_min_size(r.min, egui::vec2(r.width(), header_h));
    let gap = 4.0;
    let over_h = if r.height() > 200.0 { (r.height() * 0.15).round() } else { 0.0 };
    let overview = Rect::from_min_max(Pos2::new(r.min.x + 8.0, r.max.y - over_h - gap), Pos2::new(r.max.x - 8.0, r.max.y - gap));
    let wave_bottom = if over_h > 0.0 { overview.min.y - gap } else { r.max.y - gap };
    let wave = Rect::from_min_max(Pos2::new(r.min.x, header.max.y + gap), Pos2::new(r.max.x, wave_bottom));
    PeerPanel { area: r, header, wave, overview: if over_h > 0.0 { overview } else { Rect::NOTHING } }
}

/// The other deck's header over its waveform (which the renderer draws):
/// its badge (A/B or player number; orange when it is master), title, and on
/// the right where it is, its tempo and pitch.  No other deck: says so.
pub fn peer_panel(ctx: &egui::Context, d: Option<&crate::snapshot::PeerDeck>, l: &PeerPanel) {
    egui::Area::new(egui::Id::new("peer_panel")).fixed_pos(l.area.min).order(egui::Order::Foreground).interactable(false).show(ctx, |ui| {
        let p = ui.painter();
        p.rect_filled(l.header, 0.0, if d.is_some_and(|d| d.incoming) { INCOMING_PANE } else { PANE });
        p.hline(l.area.x_range(), l.area.min.y + 0.5, egui::Stroke::new(1.0, COLUMN));
        let u = l.area.width() / ASPECT.x;
        let cy = l.header.center().y;
        let px = (l.header.height() / u * 0.55).min(40.0);
        let Some(d) = d else {
            label(ui, l.area.center(), Align2::CENTER_CENTER, "NO OTHER DECK", 30.0, u, DIM);
            return;
        };
        // Its playhead as the main waveform's: the skin's white line over
        // the shader's (which is the XDJ's red).
        p.vline(l.wave.center().x, l.wave.y_range(), egui::Stroke::new(2.0, TEXT));
        // Badge: a square the header's height.
        let b = Rect::from_min_size(l.header.min + egui::vec2(6.0 * u, 4.0 * u), egui::vec2(l.header.height() - 8.0 * u, l.header.height() - 8.0 * u));
        if d.master { p.rect_filled(b, 3.0 * u, BARS_ORANGE); } else { p.rect_stroke(b, 3.0 * u, egui::Stroke::new(1.5, if d.playing { TEXT } else { DIM })); }
        label(ui, b.center(), Align2::CENTER_CENTER, &d.badge, px, u, if d.master { BG } else { TEXT });
        // Deck flip: where this deck is, plain from across the room. A band
        // along the top and a tag by the badge: cyan INCOMING for a player
        // on the network, grey LOCAL for a layer of this deck.
        let (tag, tint) = if d.incoming { ("INCOMING · LINK", INCOMING) } else { ("LOCAL", DIM) };
        p.rect_filled(Rect::from_min_max(l.area.min, Pos2::new(l.area.max.x, l.area.min.y + 7.0 * u)), 0.0, tint);
        let tag_font = FontId::proportional(px * 0.72 * u);
        let tag_w = ui.fonts(|f| f.layout_no_wrap(tag.to_string(), tag_font.clone(), BG).size().x) + 12.0 * u;
        let chip = Rect::from_min_size(Pos2::new(b.max.x + 10.0 * u, cy - px * 0.5 * u), egui::vec2(tag_w, px * 1.0 * u));
        if d.incoming { p.rect_filled(chip, 3.0 * u, tint); } else { p.rect_stroke(chip, 3.0 * u, egui::Stroke::new(1.0, tint)); }
        p.text(chip.center(), Align2::CENTER_CENTER, tag, tag_font, if d.incoming { BG } else { tint });
        let secs = d.playhead_s.max(0.0);
        let time = format!("{:02}:{:02}", (secs / 60.0).floor() as u64, (secs % 60.0).floor() as u64);
        let bpm = d.bpm.map_or("--.-".to_string(), |b| format!("{b:.1}"));
        let tempo = format!("{}{:.2}%", if d.tempo_pct >= 0.0 { "+" } else { "" }, d.tempo_pct);
        let right = l.header.max.x - 12.0 * u;
        let t = label(ui, Pos2::new(right, cy), Align2::RIGHT_CENTER, &tempo, px * 0.8, u, if d.sync { SEL_BLUE } else { TEXT });
        let bp = label(ui, Pos2::new(t.min.x - 28.0 * u, cy), Align2::RIGHT_CENTER, &bpm, px, u, TEXT);
        let tm = label(ui, Pos2::new(bp.min.x - 28.0 * u, cy), Align2::RIGHT_CENTER, &time, px, u, TEXT);
        // The title in what is left, cut short rather than run under them.
        let title_x = chip.max.x + 12.0 * u;
        let room = (tm.min.x - 20.0 * u - title_x).max(0.0);
        let font = FontId::proportional(px * u);
        let mut title = d.title.clone();
        while !title.is_empty() && ui.fonts(|f| f.layout_no_wrap(title.clone(), font.clone(), TEXT).size().x) > room { title.pop(); }
        label(ui, Pos2::new(title_x, cy), Align2::LEFT_CENTER, title, px, u, TEXT);
    });
}

/// The incoming deck's colour (deck flip): a player on the network.
const INCOMING: Color32 = Color32::from_rgb(0x2b, 0xc8, 0xe8);
/// Its header, tinted so the change shows from across the room.
const INCOMING_PANE: Color32 = Color32::from_rgb(0x0c, 0x34, 0x3e);

fn label(ui: &Ui, pos: Pos2, a: Align2, s: impl ToString, px: f32, u: f32, c: Color32) -> Rect {
    ui.painter().text(pos, a, s, FontId::proportional(px * u), c)
}

/// Text in a field, left-aligned at `x` and vertically centred on `cy`. When it
/// is too long for the field and `active` is set it runs through it like an
/// LED sign: a pause at the start, a slow scroll to the end, a pause there,
/// and round again.
fn scroll_text(ui: &Ui, field: Rect, x: f32, cy: f32, text: &str, font: FontId, color: Color32, active: bool, u: f32) {
    const PAUSE: f32 = 2.5;
    let p = ui.painter().with_clip_rect(field);
    let width = p.layout_no_wrap(text.to_string(), font.clone(), color).size().x;
    let over = width - (field.max.x - x);
    if !active || over <= 1.0 {
        p.text(Pos2::new(x, cy), Align2::LEFT_CENTER, text, font, color);
        return;
    }
    let speed = 70.0 * u;
    let run = over / speed;
    let t = (ui.input(|i| i.time) as f32) % (PAUSE + run + PAUSE);
    let off = if t < PAUSE { 0.0 } else if t < PAUSE + run { (t - PAUSE) * speed } else { over };
    p.text(Pos2::new(x - off, cy), Align2::LEFT_CENTER, text, font, color);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// A stick's colour label as the unit tints its source tile (None: no label).
fn stick_color(code: u8) -> Option<Color32> {
    Some(match code {
        1 => Color32::from_rgb(200, 60, 150),   // pink
        2 => Color32::from_rgb(190, 40, 40),    // red
        3 => Color32::from_rgb(210, 110, 20),   // orange
        4 => Color32::from_rgb(190, 160, 20),   // yellow
        5 => Color32::from_rgb(40, 150, 60),    // green
        6 => Color32::from_rgb(30, 150, 170),   // aqua
        7 => Color32::from_rgb(40, 90, 200),    // blue
        8 => Color32::from_rgb(130, 60, 190),   // purple
        _ => return None,
    })
}

fn outline(ui: &Ui, r: Rect, c: Color32, u: f32) {
    ui.painter().rect_stroke(r, 0.0, Stroke::new((1.5 * u).max(1.0), c));
}

fn draw_header(ui: &Ui, ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let p = ui.painter();
    p.rect_filled(lay.header, 0.0, HEADER);

    // Source tile: where the loaded track came from.
    draw_source_tile(ui, snap, lay.source, loaded_tile(), u);

    draw_art(ui, ctx, snap.tags, "deck", lay.art);

    // Title, then length · BPM · key.
    let stems_on = snap.stems.state != StemsState::Off;
    let mut title_area = lay.title.union(lay.track_row);
    if stems_on { title_area.max.x = lay.stems_key.min.x - 8.0 * u; }
    let clip = ui.painter().with_clip_rect(title_area);
    let t = lay.title;
    scroll_text(ui, title_area, t.min.x, t.center().y, &format!("♪ {}", snap.title), FontId::proportional(33.0 * u), TEXT, true, u);
    let row = lay.track_row;
    let y = row.center().y;
    if snap.total_samples > 0 {
        let secs = snap.total_secs().round() as u64;
        clip.text(Pos2::new(row.min.x + 35.0 * u, y), Align2::LEFT_CENTER, format!("{:02}:{:02}", secs / 60, secs % 60), FontId::proportional(33.0 * u), TEXT);
        let bpm = snap.beat_grid.map(|g| format!("{:.1}", g.bpm)).unwrap_or_else(|| "0.0".into());
        clip.text(Pos2::new(row.min.x + 170.0 * u, y), Align2::LEFT_CENTER, bpm, FontId::proportional(33.0 * u), TEXT);
        if let Some(k) = snap.shown_key() {
            clip.text(Pos2::new(row.min.x + 265.0 * u, y), Align2::LEFT_CENTER, k, FontId::proportional(33.0 * u), TEXT);
        }
    }
    // ⓘ opens INFO.
    let i = lay.info_btn;
    if tap(ui, i.expand(10.0 * u), "cdj-info").0 { out.push(Event::Ui(UiEvent::Screen(TopScreen::Info))); }
    p.circle_filled(i.center(), i.width() * 0.5, TEXT);
    label(ui, i.center(), Align2::CENTER_CENTER, "i", 20.0, u, Color32::BLACK);

    // A track on its way in (downloading, or decoding): LOADING right of ⓘ
    // with a sweep under it, from the press of LOAD until the track lands.
    // (The browse screen has its own; LOAD comes here, so this is the one
    // seen while an online track downloads.)
    if snap.loading.is_some() {
        let (x0, x1) = (i.max.x + 18.0 * u, title_area.max.x - 10.0 * u);
        if x1 > x0 + 40.0 * u {
            label(ui, Pos2::new(x0, i.center().y - 3.0 * u), Align2::LEFT_CENTER, "LOADING", 20.0, u, BARS_ORANGE);
            let track = Rect::from_min_max(Pos2::new(x0, i.max.y + 2.0 * u), Pos2::new(x1, i.max.y + 5.0 * u));
            p.rect_filled(track, 0.0, Color32::from_gray(60));
            let t = ui.input(|inp| inp.time) as f32;
            let seg = track.width() * 0.3;
            let at = track.min.x + (t * 0.9).fract() * (track.width() + seg) - seg;
            let lit = Rect::from_min_max(Pos2::new(at.max(track.min.x), track.min.y), Pos2::new((at + seg).min(track.max.x), track.max.y));
            if lit.width() > 0.0 { p.rect_filled(lit, 0.0, BARS_ORANGE); }
            ui.ctx().request_repaint();
        }
    }

    // BEAT LOOP / KEY SHIFT / BEAT JUMP touch keys: each opens its panel
    // under the waveform (again, or another key, closes or swaps it).
    let open = panel(ctx);
    let targets = [Some(Panel::BeatLoop), Some(Panel::KeyShift), Some(Panel::BeatJump)];
    for ((k, (a, b)), target) in lay.keys.iter().zip([("BEAT", "LOOP"), ("KEY", "SHIFT"), ("BEAT", "JUMP")]).zip(targets) {
        if let Some(t) = target {
            if tap(ui, *k, &format!("cdj-key-{a}{b}")).0 {
                set_panel(ctx, if open == t { Panel::None } else { t });
            }
        }
        let lit = target.is_some() && target == Some(open);
        p.rect_filled(*k, 0.0, if lit { KEY_LIT } else { KEY_FACE });
        let bar = Rect::from_center_size(Pos2::new(k.center().x, k.max.y - 3.0 * u), Vec2::new(56.0 * u, 3.0 * u));
        p.rect_filled(bar, 0.0, KEY_EDGE);
        label(ui, Pos2::new(k.center().x, k.min.y + 33.0 * u), Align2::CENTER_CENTER, a, 21.0, u, TEXT);
        label(ui, Pos2::new(k.center().x, k.min.y + 57.0 * u), Align2::CENTER_CENTER, b, 21.0, u, TEXT);
    }

    // STEMS (MENU → STEMS on): opens the stems panel.  Grey while the
    // track's stems load or when it has none; a blue underline while the
    // mix is changed and the panel is closed.
    if stems_on {
        let k = lay.stems_key;
        if tap(ui, k, "cdj-key-stems").0 {
            set_panel(ctx, if open == Panel::Stems { Panel::None } else { Panel::Stems });
        }
        let ready = snap.stems.state.playable();
        p.rect_filled(k, 0.0, if open == Panel::Stems { KEY_LIT } else { KEY_FACE });
        let changed = ready && snap.stems.changed() && open != Panel::Stems;
        let bar = Rect::from_center_size(Pos2::new(k.center().x, k.max.y - 3.0 * u), Vec2::new(if changed { 90.0 } else { 56.0 } * u, 3.0 * u));
        p.rect_filled(bar, 0.0, if changed { KEY_LIT } else { KEY_EDGE });
        // The model downloading (first use): the bar fills as it goes, so it
        // shows with the panel closed too.
        if let StemsState::Downloading(pc) = snap.stems.state {
            let wide = Rect::from_center_size(bar.center(), Vec2::new(90.0 * u, 3.0 * u));
            p.rect_filled(wide, 0.0, KEY_EDGE);
            p.rect_filled(Rect::from_min_size(wide.min, Vec2::new(wide.width() * pc as f32 / 100.0, wide.height())), 0.0, KEY_LIT);
        }
        label(ui, Pos2::new(k.center().x, k.min.y + 45.0 * u), Align2::CENTER_CENTER, "STEMS", 21.0, u, if ready { TEXT } else { DIM });
    }
}

/// Bars.beats to the next point, as the countdown shows it ("--.-" if none).
fn bars_text(v: Option<(u32, u32)>) -> String {
    match v {
        Some((bars, beats)) => format!("{bars:02}.{beats}"),
        None => "--.-".into(),
    }
}

fn draw_field(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let p = ui.painter();

    // Beat countdowns. The lower (blue) row counts to the next memory point
    // and reads a red 00.0 while the playhead sits on one; hot cues are not
    // counted. The upper (orange) row stays "--.-" here (on the unit it
    // counts to a touched overview point, which freedj has not got).
    let b = lay.bars;
    let on_memory = snap.beat_grid.filter(|g| g.bpm > 0.0).is_some_and(|g| {
        let half_beat = snap.sample_rate as f64 * 30.0 / g.bpm * snap.channels as f64;
        snap.memory_cues.iter().any(|&m| (m as f64 - snap.position as f64).abs() < half_beat)
    });
    let mem = if on_memory { Some((0, 0)) } else { bars_to_next(snap, snap.memory_cues.iter().copied()) };
    for (row, v, c) in [(0.25, None, BARS_ORANGE), (0.75, mem, if on_memory { RED } else { BARS_BLUE })] {
        let y = b.min.y + b.height() * row;
        let r = label(ui, Pos2::new(b.min.x + 62.0 * u, y), Align2::RIGHT_CENTER, bars_text(v), 22.0, u, c);
        label(ui, Pos2::new(r.max.x + 7.0 * u, y), Align2::LEFT_CENTER, "Bars", 15.0, u, c);
    }

    draw_phase_meter(ui, snap, lay, u);

    wave_touch(ui, snap, lay.wave, out);

    // Grid ticks above and below the waveform, red on downbeats — on the
    // same column → x mapping the shader uses, so they sit on the waveform's
    // beats — and the 16 / 32 marks under them.
    if let (Some(g), true) = (snap.beat_grid, snap.total_samples > 0) {
        let hop = opendeck_analysis::waveform::HOP_SIZE as f64;
        let ch = snap.channels.max(1) as f64;
        let w = lay.wave;
        let cols = snap.cols_visible.max(1.0) as f64;
        let px = OutPx::of(ui, w, cols);
        let play_col = px.playhead(snap.position as f64 / ch / hop);
        let ph = snap.playhead_frac as f64;   // Waveform Current Position
        let x_of = |frame: f64| px.snap(w.min.x + ((frame / hop - play_col) / cols + ph) as f32 * w.width());
        let period = snap.sample_rate as f64 * 60.0 / g.bpm;
        let first_frame = (play_col - cols * ph) * hop;
        let k0 = ((first_frame - g.anchor_sample as f64) / period).floor() as i64;
        let k1 = k0 + (cols * hop / period).ceil() as i64 + 2;
        let stroke = |c| Stroke::new(px.width(1.5 * u), c);
        for k in k0..=k1 {
            let x = x_of(g.sample_of_beat(k, snap.sample_rate) as f64);
            if x < w.min.x || x > w.max.x { continue; }
            let down = (k + g.downbeat_offset as i64).rem_euclid(4) == 0;
            for t in [lay.ticks_top, lay.ticks_bot] {
                p.line_segment([Pos2::new(x, t.min.y), Pos2::new(x, t.max.y)], stroke(if down { RED } else { TICK }));
            }
        }
        // 16 and 32 beats ahead of the playhead, not on a particular beat: a
        // CDJ-3000 keeps them still while the waveform scrolls under them,
        // past the track's end too (2026-11-12, at 3.1, 5.3 and 8.0 s).
        for (n, num) in [(16.0, "16"), (32.0, "32")] {
            let x = ahead_x(w, n * period / hop, cols, snap.playhead_frac);
            if x <= w.max.x {
                label(ui, Pos2::new(x, lay.ticks_bot.max.y + 8.0 * u), Align2::CENTER_CENTER, num, 17.0, u, TEXT);
            }
        }
    }

    // Hot cues, memory points and the cue on the enlarged waveform: a green
    // lettered box and a red ▼ over the top ticks, an orange ▲ under the
    // bottom ones.
    if snap.total_samples > 0 {
        let hop = opendeck_analysis::waveform::HOP_SIZE as f64;
        let ch = snap.channels.max(1) as f64;
        let w = lay.wave;
        let cols = snap.cols_visible.max(1.0) as f64;
        let px = OutPx::of(ui, w, cols);
        let play_col = px.playhead(snap.position as f64 / ch / hop);
        let ph = snap.playhead_frac as f64;
        let x_of = |s: u64| px.snap(w.min.x + ((s as f64 / ch / hop - play_col) / cols + ph) as f32 * w.width());
        let on = |x: f32| x >= w.min.x - 20.0 * u && x <= w.max.x;
        let top = lay.ticks_top.min.y - 6.0 * u;
        for &m in snap.memory_cues {
            let x = x_of(m);
            if !on(x) { continue; }
            p.add(Shape::convex_polygon(vec![Pos2::new(x - 8.0 * u, top), Pos2::new(x + 8.0 * u, top), Pos2::new(x, top + 14.0 * u)],
                                        RED, Stroke::NONE));
        }
        for (i, c) in snap.hot_cues.iter().enumerate() {
            let Some(pos) = c else { continue };
            let x = x_of(*pos);
            if !on(x) { continue; }
            let b = Rect::from_min_size(Pos2::new(x, top), Vec2::new(17.0 * u, 16.0 * u));
            p.rect_filled(b, 0.0, snap.hot_color(i, CUE_GREEN));
            label(ui, b.center(), Align2::CENTER_CENTER, (b'A' + i as u8) as char, 13.0, u, Color32::BLACK);
        }
        let x = x_of(snap.cue_point);
        if on(x) {
            let y = lay.ticks_bot.max.y;
            p.add(Shape::convex_polygon(vec![Pos2::new(x, y), Pos2::new(x + 9.0 * u, y + 16.0 * u), Pos2::new(x - 9.0 * u, y + 16.0 * u)],
                                        BARS_ORANGE, Stroke::NONE));
        }
    }

    // Active loop: an orange marker at its start and "↻ n" under it, kept
    // while the loop runs (the shader shades the looped span).
    if snap.loop_active && snap.total_samples > 0 {
        let hop = opendeck_analysis::waveform::HOP_SIZE as f64;
        let ch = snap.channels.max(1) as f64;
        let w = lay.wave;
        let cols = snap.cols_visible.max(1.0) as f64;
        let play_col = snap.position as f64 / ch / hop;
        let x = w.min.x + ((snap.loop_start as f64 / ch / hop - play_col) / cols + snap.playhead_frac as f64) as f32 * w.width();
        if x >= w.min.x && x <= w.max.x {
            let m = lay.loop_mark;
            let tri = vec![Pos2::new(x - 9.0 * u, m.min.y + 16.0 * u), Pos2::new(x + 9.0 * u, m.min.y + 16.0 * u), Pos2::new(x, m.min.y)];
            p.add(Shape::convex_polygon(tri, BARS_ORANGE, Stroke::NONE));
            let y = m.min.y + 32.0 * u;
            loop_icon(ui, Pos2::new(x + 2.0 * u, y), u, BARS_ORANGE);
            if snap.loop_beats > 0.0 {
                label(ui, Pos2::new(x + 30.0 * u, y), Align2::LEFT_CENTER, beats_label(snap.loop_beats), 24.0, u, BARS_ORANGE);
            }
        }
    }

    // Playhead: white, through the whole field; in the middle, or to the
    // left (Waveform Current Position).
    let f = lay.field;
    let x = f.min.x + f.width() * snap.playhead_frac;
    p.line_segment([Pos2::new(x, f.min.y), Pos2::new(x, f.max.y)], Stroke::new((3.0 * u).max(1.0), TEXT));

    // ZOOM | GRID: the rotary's mode, a tap flips it.
    let z = lay.zoom;
    let (flip, _) = tap(ui, z.union(Rect::from_min_size(Pos2::new(z.max.x, z.min.y), Vec2::new(64.0 * u, z.height()))), "cdj-zoom-grid");
    if flip { out.push(Event::Ui(UiEvent::ZoomGridMode)); }
    // The boxed word is the live mode: "[ZOOM] – GRID" or "– ZOOM [GRID]".
    if snap.zoom_grid_mode {
        let g = Rect::from_min_size(Pos2::new(z.min.x + 68.0 * u, z.min.y), Vec2::new(47.0 * u, z.height()));
        outline(ui, g, ZOOM_BLUE, u);
        label(ui, g.center(), Align2::CENTER_CENTER, "GRID", 15.0, u, ZOOM_BLUE);
        label(ui, Pos2::new(g.min.x - 9.0 * u, z.center().y), Align2::RIGHT_CENTER, "– ZOOM", 15.0, u, DIM);
    } else {
        outline(ui, z, ZOOM_BLUE, u);
        label(ui, z.center(), Align2::CENTER_CENTER, "ZOOM", 15.0, u, ZOOM_BLUE);
        label(ui, Pos2::new(z.max.x + 9.0 * u, z.center().y), Align2::LEFT_CENTER, "– GRID", 15.0, u, DIM);
    }
}

/// Whether the phase-meter slot shows the meter (the unit's PHASE METER view)
/// or is left to the waveform view. Screen state, like the panels; a tap on
/// the slot switches, as on the unit.
/// The INFO screen's selected player tab (our own number until another is tapped).
pub fn info_player(ctx: &egui::Context, own: u8) -> u8 {
    ctx.data(|d| d.get_temp::<u8>(Id::new("cdj3k-info-player"))).unwrap_or(own)
}

/// The meter slot shows the waveform view (the phase meter is switched off).
pub fn waveform_view(ctx: &egui::Context) -> bool { !meter_shown(ctx) }

/// The phase meter instead of the WAVEFORM view.  Off by default: a
/// CDJ-3000's [WAVEFORM/PHASE METER] setting lists "PHASE METER, WAVEFORM*"
/// in its manual, * marking the default, so the stacked waveform shows
/// without a tap; tapping the slot toggles, as on the unit.
fn meter_shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::new("cdj3k-meter-on"))).unwrap_or(false)
}

fn toggle_meter(ctx: &egui::Context) {
    let on = meter_shown(ctx);
    ctx.data_mut(|d| d.insert_temp(Id::new("cdj3k-meter-on"), !on));
}

/// The master's player number in an orange badge beside the Bars rows, and
/// the phase meter (callout 11), measured off the emulated unit: an orange
/// line for the master and a blue one for this deck, about 73 px a beat
/// (five beats either side of the white centre line), white beat ticks above
/// each line and red ones through it on the first beat of a bar. On the
/// emulator the master's line carried no ticks, most likely because freedj
/// as master sends no CDJ-3000 position packets; freedj draws the master's
/// beats from its Link beat packets so the meter shows the phase.
fn draw_phase_meter(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32) {
    let p = ui.painter();
    let other_master = snap.master_player != 0 && snap.master_player != snap.player && !snap.master;
    if other_master {
        let b = lay.master_badge;
        p.rect_filled(b, 0.0, BARS_ORANGE);
        label(ui, b.center(), Align2::CENTER_CENTER, snap.master_player, 17.0, u, Color32::BLACK);
    }
    let r = lay.meter;
    // This deck is the sync master: the slot says so (both views) — unless
    // it is one layer of a dual deck, whose slot shows the other layer.
    if snap.master && !snap.layer_peer {
        let t = Rect::from_center_size(r.center(), Vec2::new(190.0 * u, 32.0 * u));
        p.rect_filled(t, 2.0, BARS_ORANGE);
        label(ui, t.center(), Align2::CENTER_CENTER, "MASTER PLAYER", 18.0, u, Color32::BLACK);
        return;
    }
    let resp = ui.interact(r, Id::new("cdj3k-meter"), egui::Sense::click());
    if resp.clicked() { toggle_meter(ui.ctx()); }
    // Shown once there is another player to follow; the meter of a deck
    // alone has nothing to measure against.
    // A dual deck's other layer is always there to show.
    if !(snap.linked || snap.beat2_bpm > 0.0 || snap.layer_peer) { return; }
    if !meter_shown(ui.ctx()) { return draw_wave_view(ui, snap, wave_view_rect(lay), lay.wave.center().x, lay.wave.width(), u); }
    let beat_px = 73.0 * u;
    let cx = r.center().x;
    let master_bib = if snap.beat2_beat_in_bar > 0 { snap.beat2_beat_in_bar as i32 } else { 1 };
    let our_bib = snap.beat_in_bar().unwrap_or(1) as i32;
    let rows = [
        (r.min.y + 19.0 * u, (!snap.master && snap.beat2_bpm > 0.0).then_some(snap.beat2_phase_beats), master_bib, BARS_ORANGE),
        (r.min.y + 52.0 * u, snap.beat_phase(), our_bib, ZOOM_BLUE),
    ];
    for (y, phase, bib, col) in rows {
        p.line_segment([Pos2::new(r.min.x, y), Pos2::new(r.max.x, y)], Stroke::new(4.0 * u, col));
        let Some(ph) = phase else { continue };
        for i in -6..=6i32 {
            let x = cx + (i as f32 - ph) * beat_px;
            if x < r.min.x || x > r.max.x { continue; }
            if (i + bib - 1).rem_euclid(4) == 0 {
                p.line_segment([Pos2::new(x, y - 15.0 * u), Pos2::new(x, y + 15.0 * u)], Stroke::new(2.0 * u, RED));
            } else {
                p.line_segment([Pos2::new(x, y - 14.0 * u), Pos2::new(x, y - 2.0 * u)], Stroke::new(2.0 * u, TEXT));
            }
        }
    }
    p.line_segment([Pos2::new(cx, r.min.y + 6.0 * u), Pos2::new(cx, r.max.y - 4.0 * u)], Stroke::new(3.0 * u, TEXT));
}

/// The meter slot's WAVEFORM view (photographed off a CDJ-3000, zoomed with the
/// main waveform): the other
/// player's waveform, thin, above the main waveform, with its own beat grid
/// (ticks along both edges, red on the first beat of a bar) moving with it
/// past a white line at its playhead.  The scale is this deck's tempo, so
/// when the other track is at the same tempo and in phase its beats line up
/// with this deck's grid on the main waveform, and when it is not they drift.
/// How wide one beat at `bpm` is across `wave_w` at the main waveform's zoom
/// (`cols` analysis columns across it).
fn zoom_beat_px(wave_w: f32, cols: f32, sample_rate: u32, bpm: f32) -> f32 {
    let sr = if sample_rate > 0 { sample_rate } else { 44_100 } as f32;
    wave_w / cols.max(1.0) * sr * 60.0 / (bpm * opendeck_analysis::waveform::HOP_SIZE as f32)
}

/// The looped span's shade, as the main waveform's (renderer `loop_bg`, CDJ style).
const REMOTE_LOOP_BG: Color32 = Color32::from_rgb(72, 52, 10);

/// Where the WAVEFORM view draws: from the slot's left (past the badge and
/// the Bars labels) to the right edge of the enlarged waveform, as on the
/// unit (emulator, fw 3.22: x 274..1279 of 1280, its playhead on the main
/// waveform's at x 639).  The phase meter keeps the narrower slot.
fn wave_view_rect(lay: &Layout) -> Rect {
    Rect::from_min_max(lay.meter.min, Pos2::new(lay.wave.max.x, lay.meter.max.y))
}

fn draw_wave_view(ui: &Ui, snap: &DeckSnapshot, r: Rect, cx: f32, wave_w: f32, u: f32) {
    let p = ui.painter().with_clip_rect(r);
    // The same zoom as the main waveform: its columns across its width set how
    // wide a beat is, of this deck's grid, or with no track loaded of the
    // other player's tempo (so zooming works before anything is loaded);
    // with neither, the phase meter's width.
    let tempo = snap.beat_grid.filter(|g| g.bpm > 0.0).map(|g| g.bpm as f32)
        .or_else(|| snap.remote_wave.as_ref().map(|w| w.bpm * w.pitch).filter(|b| *b > 0.0))
        .or_else(|| (snap.beat2_bpm > 0.0).then_some(snap.beat2_bpm));
    let beat_px = match tempo {
        Some(bpm) => zoom_beat_px(wave_w, snap.cols_visible, snap.sample_rate, bpm),
        None => 73.0 * u,
    };
    if let Some(w) = &snap.remote_wave {
        let (mid, half) = (r.center().y, 24.0 * u);
        // Points per 1/150 s of the other track: its media seconds pass at
        // its pitch, and a beat of this deck is `beat_px` wide.
        let our_bpm = snap.beat_grid.map_or(w.bpm * w.pitch, |g| g.bpm as f32 * snap.fader_speed);
        let per_entry = beat_px * our_bpm / 60.0 / w.pitch / 150.0;
        let per_sec = per_entry * 150.0;
        let head = w.playhead_s as f32;
        let bytes = &w.data.bytes;
        let n = bytes.len();
        let first = head * 150.0;
        // Its active loop: the looped span shaded amber behind the waveform,
        // as the main waveform shades ours (the unit draws no in/out lines).
        if let Some((a, b)) = w.active_loop {
            let (xa, xb) = (cx + (a as f32 - head) * per_sec, cx + (b as f32 - head) * per_sec);
            if xb > r.min.x && xa < r.max.x {
                p.rect_filled(Rect::from_min_max(Pos2::new(xa.max(r.min.x), r.min.y), Pos2::new(xb.min(r.max.x), r.max.y)), 0.0, REMOTE_LOOP_BG);
            }
        }
        let mode = WAVE_MODE.load(std::sync::atomic::Ordering::Relaxed);
        let bands = &w.data.bands;
        let rgb = &w.data.rgb;
        let coloured = (mode == 0 && !rgb.is_empty()) || (mode == 1 && !bands.is_empty());
        let draw_rgb = mode == 0 && !rgb.is_empty();
        let mut x = r.min.x;
        while x < r.max.x {
            let (a, b) = (first + (x - cx) / per_entry, first + (x + 1.0 - cx) / per_entry);
            // Before the track starts there is nothing to draw.  (Clamped
            // to 0 instead, every pixel there drew the first entry: a flat
            // bar from the strip's left edge to the playhead of a deck near
            // its start.)
            if b <= 0.0 { x += 1.0; continue; }
            let (a, b) = ((a.floor().max(0.0)) as usize, (b.ceil().max(0.0)) as usize);
            if draw_rgb {
                if a < rgb.len() {
                    // The player's own RGB levels, drawn as a CDJ-3000 draws
                    // them: the tallest entry under the pixel as the outer
                    // layer, the mean as the core (`pwv5_layers`).
                    let own_end = b.max(a + 1).min(rgb.len());
                    let both_end = (own_end + (own_end - a)).min(rgb.len());
                    let (outer, outer_c, core, core_c) = pwv5_layers(&rgb[a..own_end], &rgb[a..both_end]);
                    for (frac, col) in [(outer, outer_c), (core, core_c)] {
                        if frac > 0.0 {
                            let hh = half * frac;
                            p.line_segment([Pos2::new(x + 0.5, mid - hh), Pos2::new(x + 0.5, mid + hh)], Stroke::new(1.0_f32, col));
                        }
                    }
                }
            } else if coloured {
                if a < bands.len() {
                    let m = bands[a..b.max(a + 1).min(bands.len())].iter().fold([0u8; 3], |m, v| [m[0].max(v[0]), m[1].max(v[1]), m[2].max(v[2])]);
                    if let Some((col, frac)) = band_style(mode, m) {
                        let hh = half * frac;
                        p.line_segment([Pos2::new(x + 0.5, mid - hh), Pos2::new(x + 0.5, mid + hh)], Stroke::new(1.0_f32, col));
                    }
                }
            } else if a < n {
                let (h, wh) = bytes[a..b.max(a + 1).min(n)].iter().fold((0u8, 0u8), |m, &v| {
                    let (h, wh) = (v & 0x1f, v >> 5);
                    if h > m.0 { (h, wh) } else { m }
                });
                if h > 0 {
                    let k = wh as f32 / 7.0;
                    let col = Color32::from_rgb((18.0 + 190.0 * k) as u8, (96.0 + 120.0 * k) as u8, (151.0 + 80.0 * k) as u8);
                    let hh = half * h as f32 / 31.0;
                    p.line_segment([Pos2::new(x + 0.5, mid - hh), Pos2::new(x + 0.5, mid + hh)], Stroke::new(1.0_f32, col));
                }
            }
            x += 1.0;
        }
        // A dual deck's other layer: its letter, title and tempo, top left
        // on a dark plate so it reads over the waveform.
        if let Some(name) = &w.label {
            let font = FontId::proportional(13.0 * u);
            let g = ui.painter().layout_no_wrap(name.clone(), font, TEXT);
            let at = Pos2::new(r.min.x + 6.0 * u, r.min.y + 3.0 * u);
            p.rect_filled(Rect::from_min_size(at - Vec2::new(3.0 * u, 1.0 * u), g.size() + Vec2::new(6.0 * u, 2.0 * u)), 2.0, Color32::from_black_alpha(190));
            p.galley(at, g, TEXT);
        }
        // Its beat grid, drawn where its beats are in the track.
        let span = (r.width() / per_sec) * 0.6;
        for b in w.data.beats.iter().filter(|b| ((b.time_ms as f32 / 1000.0) - head).abs() < span) {
            let x = cx + (b.time_ms as f32 / 1000.0 - head) * per_sec;
            if x < r.min.x || x > r.max.x { continue; }
            let bar = b.beat_in_bar == 1;
            let col = if bar { RED } else { TEXT };
            let len = if bar { 12.0 } else { 8.0 } * u;
            p.line_segment([Pos2::new(x, r.min.y + 2.0 * u), Pos2::new(x, r.min.y + 2.0 * u + len)], Stroke::new(2.0 * u, col));
            p.line_segment([Pos2::new(x, r.max.y - 2.0 * u), Pos2::new(x, r.max.y - 2.0 * u - len)], Stroke::new(2.0 * u, col));
            p.line_segment([Pos2::new(x, r.min.y + 14.0 * u), Pos2::new(x, r.max.y - 14.0 * u)],
                           Stroke::new(1.0_f32, if bar { Color32::from_rgb(110, 40, 40) } else { Color32::from_rgb(60, 60, 60) }));
        }
    }
    else if snap.beat2_bpm > 0.0 && !snap.master && snap.master_player != 0 {
        // No waveform yet (the master's data has not come, or this deck has
        // no track): a grid from the live beats, as the phase meter has it,
        // spaced on this deck's tempo when there is one.  With no master on
        // the network the view stays empty, as on the unit.
        let spacing = snap.beat_grid.map_or(beat_px, |g| beat_px * (g.bpm as f32 * snap.fader_speed) / snap.beat2_bpm);
        let bib = if snap.beat2_beat_in_bar > 0 { snap.beat2_beat_in_bar as i32 } else { 1 };
        for i in -9..=9i32 {
            let x = cx + (i as f32 - snap.beat2_phase_beats) * spacing;
            if x < r.min.x || x > r.max.x { continue; }
            let bar = (i + bib - 1).rem_euclid(4) == 0;
            let col = if bar { RED } else { TEXT };
            let len = if bar { 12.0 } else { 8.0 } * u;
            p.line_segment([Pos2::new(x, r.min.y + 2.0 * u), Pos2::new(x, r.min.y + 2.0 * u + len)], Stroke::new(2.0 * u, col));
            p.line_segment([Pos2::new(x, r.max.y - 2.0 * u), Pos2::new(x, r.max.y - 2.0 * u - len)], Stroke::new(2.0 * u, col));
            p.line_segment([Pos2::new(x, r.min.y + 14.0 * u), Pos2::new(x, r.max.y - 14.0 * u)],
                           Stroke::new(1.0_f32, if bar { Color32::from_rgb(110, 40, 40) } else { Color32::from_rgb(60, 60, 60) }));
        }
    }
    p.line_segment([Pos2::new(cx, r.min.y + 2.0 * u), Pos2::new(cx, r.max.y - 2.0 * u)], Stroke::new(2.5 * u, TEXT));
}

/// Which GRID ADJUST keys are lit: SNAP GRID, SHIFT GRID, ◀◀ 1/2, ▶▶ 1/2,
/// RESET. The unit's rules (docs/design/cdj-grid-adjust.md): SNAP after a
/// hand-set cue, SHIFT while SYNC holds a jog offset, RESET once edited.
fn grid_keys_lit(have_grid: bool, cue_set: bool, sync_offset: f32, grid_edited: bool) -> [bool; 5] {
    [
        have_grid && cue_set,
        have_grid && sync_offset.abs() > 0.005,
        have_grid,
        have_grid,
        grid_edited,
    ]
}

/// Where a mark `cols_ahead` waveform columns past the playhead sits on the
/// enlarged waveform `w` showing `cols` columns: the playhead is centred, so
/// it depends on the tempo and zoom only, never on the position.
fn ahead_x(w: Rect, cols_ahead: f64, cols: f64, playhead_frac: f32) -> f32 {
    w.min.x + (cols_ahead / cols.max(1.0) + playhead_frac as f64) as f32 * w.width()
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    /// The meter slot starts in the WAVEFORM view (the stacked waveform), a
    /// CDJ-3000's default; a tap switches to the phase meter and back.
    /// With the phase meter first, OpenDeck fetched and drew the master's
    /// waveform only after a tap (Dan, 2026-11-20: "I had to click").
    /// The WAVEFORM view runs from the slot's left to the right edge of the
    /// screen, as the unit draws it (x 274..1279 of 1280 on the emulator),
    /// and its playhead is the enlarged waveform's (x 639): the strip was
    /// the phase meter's 272..1008 (Dan: "goes all the way to the right
    /// edge").
    #[test]
    fn the_waveform_view_reaches_the_right_edge() {
        for panel_open in [false, true] {
            let lay = layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)), panel_open);
            let r = wave_view_rect(&lay);
            assert_eq!((r.min.x, r.max.x), (272.0, 1280.0));
            assert_eq!((r.min.y, r.max.y), (lay.meter.min.y, lay.meter.max.y));
            assert_eq!(lay.wave.center().x, 640.0, "the strip's playhead is the main waveform's");
            assert_eq!((lay.meter.min.x, lay.meter.max.x), (272.0, 1008.0), "the phase meter keeps its slot");
        }
    }

    #[test]
    fn the_meter_slot_starts_on_the_waveform_view() {
        let ctx = egui::Context::default();
        assert!(waveform_view(&ctx), "WAVEFORM by default, as a CDJ-3000");
        toggle_meter(&ctx);
        assert!(!waveform_view(&ctx), "a tap: the phase meter");
        toggle_meter(&ctx);
        assert!(waveform_view(&ctx), "and back");
    }

    /// The WAVEFORM view zooms with the main waveform, also with no track
    /// loaded (a beat of the other player's tempo then): fewer columns
    /// across, wider beats; a faster tempo, narrower ones.
    #[test]
    fn the_waveform_view_zooms_without_a_track() {
        let w = zoom_beat_px(1000.0, 400.0, 44_100, 128.0);
        assert!((zoom_beat_px(1000.0, 200.0, 44_100, 128.0) - 2.0 * w).abs() < 1e-3, "zoomed in: twice as wide");
        assert!((zoom_beat_px(1000.0, 400.0, 44_100, 256.0) - w / 2.0).abs() < 1e-3, "twice the tempo: half as wide");
        assert_eq!(zoom_beat_px(1000.0, 400.0, 0, 128.0), w, "no track: 44.1 kHz assumed");
    }

    /// The 16 / 32 marks: 16 and 32 beats right of the centred playhead,
    /// 32 twice as far as 16, wherever the playhead is (they are computed
    /// without it), as a CDJ-3000 draws them.
    #[test]
    fn beat_marks_sit_still_ahead_of_the_playhead() {
        let w = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(1280.0, 200.0));
        let (x16, x32) = (ahead_x(w, 160.0, 1280.0, 0.5), ahead_x(w, 320.0, 1280.0, 0.5));
        assert_eq!((x16, x32), (800.0, 960.0));
        assert!((x32 - 640.0 - 2.0 * (x16 - 640.0)).abs() < 1e-3);
    }

    /// The panels' pages as read off the unit (page 2 of BEAT LOOP is not in
    /// the manual).
    #[test]
    fn loop_and_jump_pages_match_the_unit() {
        let labels = |p: &[f32]| p.iter().map(|b| beats_label(*b)).collect::<Vec<_>>();
        assert_eq!(labels(&LOOP_PAGES[0]), ["1/4", "1/2", "1", "2", "4", "8", "16", "32"]);
        assert_eq!(labels(&LOOP_PAGES[1]), ["3/4", "1", "3/2", "3", "5", "6", "7", "9"]);
        assert_eq!(labels(&JUMP_PAGES[0]), ["1/2", "1", "2", "4"]);
        assert_eq!(labels(&JUMP_PAGES[1]), ["8", "16", "32", "64"]);
        assert_eq!(beats_label(2.5), "2.50", "an odd length still prints");
    }

    #[test]
    fn readouts_format_like_the_unit() {
        // Two-digit bars: the unit reads "00.0" on a memory point.
        assert_eq!(bars_text(Some((4, 2))), "04.2");
        assert_eq!(bars_text(Some((0, 0))), "00.0");
        assert_eq!(bars_text(Some((82, 2))), "82.2");
        assert_eq!(bars_text(None), "--.-");
        assert_eq!(size_text(768 << 20), ("0.8".to_string(), "GB"));
        assert_eq!(size_text(700_000_000), ("0.7".to_string(), "GB"));
        assert_eq!(size_text(31_457_280_000), ("31.5".to_string(), "GB"));
        assert_eq!(size_text(0), ("0.0".to_string(), "GB"));
    }

    /// Every region sits on the screen, scales with it, and a touch panel
    /// (or GRID ADJUST) shrinks the waveform field and lifts the ZOOM pill.
    #[test]
    fn layout_fits_scales_and_shrinks_for_panels() {
        let screen = Rect::from_min_size(Pos2::new(40.0, 20.0), ASPECT);
        let all = |l: &Layout| vec![l.header, l.source, l.art, l.title, l.track_row, l.info_btn, l.bars, l.field,
                                    l.ticks_top, l.wave, l.ticks_bot, l.zoom, l.loop_mark, l.page, l.player, l.track,
                                    l.time, l.tempo, l.bpm, l.overview, l.ruler, l.mt, l.key, l.strip_overview];
        for open in [false, true] {
            let l = layout(screen, open);
            for (i, r) in all(&l).iter().enumerate() {
                assert!(screen.expand(0.5).contains_rect(*r), "region {i} {r:?} off screen (panel {open})");
            }
            for k in l.keys.iter().chain(l.panel.iter()) { assert!(screen.contains_rect(*k)); }
            assert!(l.wave.max.y <= l.field.max.y && l.wave.min.y >= l.field.min.y);
        }
        let (shut, open) = (layout(screen, false), layout(screen, true));
        assert!(open.wave.height() < shut.wave.height());
        assert!(open.zoom.max.y < open.panel[0].min.y, "pill above the key row");
        assert!(shut.zoom.min.y > shut.wave.max.y);
        // Twice the size: every region scales about the origin.
        let big = layout(Rect::from_min_size(Pos2::ZERO, ASPECT * 2.0), false);
        let one = layout(Rect::from_min_size(Pos2::ZERO, ASPECT), false);
        assert!((big.wave.width() - 2.0 * one.wave.width()).abs() < 0.01);
        assert!((big.overview.min.y - 2.0 * one.overview.min.y).abs() < 0.01);
    }

    #[test]
    fn cover_art_decodes_png_and_rejects_garbage() {
        let mut png_bytes = Vec::new();
        {
            let mut e = png::Encoder::new(&mut png_bytes, 2, 2);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]).unwrap();
        }
        let img = decode_art("image/png", &png_bytes).expect("png decodes");
        assert_eq!(img.size, [2, 2]);
        assert_eq!(img.pixels[0], Color32::from_rgb(255, 0, 0));
        assert!(decode_art("image/jpeg", b"not an image").is_none());
        assert!(decode_art("image/png", &png_bytes[..10]).is_none(), "truncated");
    }
}

#[cfg(test)]
mod grid_key_tests {
    use super::grid_keys_lit;

    #[test]
    fn grid_keys_follow_the_units_rules() {
        // Fresh load: only the 1/2 keys.
        assert_eq!(grid_keys_lit(true, false, 0.0, false), [false, false, true, true, false]);
        // A hand-set cue lights SNAP.
        assert_eq!(grid_keys_lit(true, true, 0.0, false)[0], true);
        // A held sync offset (either sign) lights SHIFT; jitter below the
        // threshold does not.
        assert!(grid_keys_lit(true, false, 0.2, false)[1]);
        assert!(grid_keys_lit(true, false, -0.2, false)[1]);
        assert!(!grid_keys_lit(true, false, 0.003, false)[1]);
        // An edited grid lights RESET.
        assert!(grid_keys_lit(true, false, 0.0, true)[4]);
        // No grid: nothing to snap, shift or slide.
        assert_eq!(grid_keys_lit(false, true, 0.2, false), [false, false, false, false, false]);
    }
}

/// GRID ADJUST's key row (replaces a touch panel): SNAP GRID (CUE), SHIFT
/// GRID, ◀◀ 1/2, ▶▶ 1/2, RESET. Measured on the unit: 116×84 keys at y 383.
/// SNAP GRID lights once a cue has been set by hand (the unit keeps it dim
/// while the only cue is the one placed at load). SHIFT GRID lights while
/// SYNC holds a phase offset left by a jog nudge and folds it into the grid;
/// RESET lights once the grid is edited.
fn draw_grid_keys(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    use crate::input::GridAdjust as G;
    let sc = lay.screen;
    let key = |x: f32| Rect::from_min_max(Pos2::new(sc.min.x + x * u, sc.min.y + 383.0 * u), Pos2::new(sc.min.x + (x + 116.0) * u, sc.min.y + 467.0 * u));
    let lit = grid_keys_lit(snap.beat_grid.is_some(), snap.cue_set, snap.sync_offset, snap.grid_edited);
    let keys: [(f32, &[&str], Option<G>, bool); 5] = [
        (315.0, &["SNAP", "GRID"], Some(G::ShiftCue), lit[0]),
        (451.0, &["SHIFT", "GRID"], Some(G::ShiftSync), lit[1]),
        (587.0, &["1/2"], Some(G::HalfBeat { forward: false }), lit[2]),
        (713.0, &["1/2"], Some(G::HalfBeat { forward: true }), lit[3]),
        (849.0, &["RESET"], Some(G::Reset), lit[4]),
    ];
    let p = ui.painter();
    for (i, (x, words, op, on)) in keys.iter().enumerate() {
        let r = key(*x);
        let (bg, edge, ink) = if *on { (Color32::from_rgb(50, 50, 50), Color32::from_rgb(125, 125, 125), TEXT) }
                              else { (Color32::from_rgb(15, 15, 15), Color32::from_rgb(38, 38, 38), Color32::from_rgb(77, 77, 77)) };
        p.rect_filled(r, 0.0, bg);
        p.rect_stroke(r.shrink(1.0 * u), 0.0, Stroke::new(2.0 * u, edge));
        if *on {
            if let Some(op) = op {
                if tap(ui, r, &format!("cdj-grid-{i}")).0 { out.push(Event::Ui(UiEvent::GridAdjust(*op))); }
            }
        }
        let n = words.len() as f32;
        let top = if i == 0 { r.center().y - 18.0 * u } else { r.center().y - (n - 1.0) * 12.0 * u };
        for (k, w) in words.iter().enumerate() {
            let px = if *w == "1/2" { 26.0 } else { 20.0 };
            label(ui, Pos2::new(r.center().x, top + 24.0 * u * k as f32), Align2::CENTER_CENTER, *w, px, u, ink);
        }
        if i == 0 { label(ui, Pos2::new(r.center().x, r.max.y - 16.0 * u), Align2::CENTER_CENTER, "(CUE)", 12.0, u, ink); }
        // The 1/2 keys carry a ◀◀ / ▶▶ tab on their inner top corner.
        if i == 2 || i == 3 {
            let fwd = i == 3;
            let (x0, x1) = if fwd { (r.min.x + 2.0 * u, r.min.x + 34.0 * u) } else { (r.max.x - 34.0 * u, r.max.x - 2.0 * u) };
            let (y0, y1) = (r.min.y + 2.0 * u, r.min.y + 16.0 * u);
            let slant = 6.0 * u;
            let tab = if fwd { vec![Pos2::new(x0, y0), Pos2::new(x1, y0), Pos2::new(x1 - slant, y1), Pos2::new(x0, y1)] }
                      else { vec![Pos2::new(x0, y0), Pos2::new(x1, y0), Pos2::new(x1, y1), Pos2::new(x0 + slant, y1)] };
            p.add(Shape::convex_polygon(tab, Color32::from_rgb(80, 80, 80), Stroke::NONE));
            let c = Pos2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            for d in [-4.0f32, 3.0] {
                let ox = c.x + d * u;
                let s = if fwd { 1.0 } else { -1.0 };
                let tri = vec![Pos2::new(ox - 3.5 * u * s, c.y - 4.0 * u), Pos2::new(ox + 3.5 * u * s, c.y), Pos2::new(ox - 3.5 * u * s, c.y + 4.0 * u)];
                p.add(Shape::convex_polygon(tri, Color32::BLACK, Stroke::NONE));
            }
        }
    }
}

/// The loop glyph: a ↻-like hook with an arrowhead, drawn (not a font glyph).
fn loop_icon(ui: &Ui, c: Pos2, u: f32, col: Color32) {
    let s = Stroke::new(2.5 * u, col);
    let p = ui.painter();
    let (l, r, t, b) = (c.x - 9.0 * u, c.x + 11.0 * u, c.y - 6.0 * u, c.y + 7.0 * u);
    p.line_segment([Pos2::new(l, b), Pos2::new(r, b)], s);
    p.line_segment([Pos2::new(r, b), Pos2::new(r, t)], s);
    p.line_segment([Pos2::new(r, t), Pos2::new(l + 4.0 * u, t)], s);
    let head = vec![Pos2::new(l + 6.0 * u, t - 6.0 * u), Pos2::new(l + 6.0 * u, t + 6.0 * u), Pos2::new(l - 2.0 * u, t)];
    p.add(Shape::convex_polygon(head, col, Stroke::NONE));
}

/// The 1 | 2 page switch at the right of a panel.
fn page_switch(ui: &Ui, ctx: &egui::Context, which: Panel, r: Rect, u: f32) {
    let cur = page(ctx, which);
    if let Some(pos) = tap_pos(ui, r, &format!("cdj-page-{which:?}")) {
        set_page(ctx, which, if pos.x < r.center().x { 1 } else { 2 });
    }
    let p = ui.painter();
    outline(ui, r, DIM, u);
    let half = |n: u8| {
        let x0 = if n == 1 { r.min.x } else { r.center().x };
        Rect::from_min_max(Pos2::new(x0, r.min.y), Pos2::new(x0 + r.width() / 2.0, r.max.y)).shrink(3.0 * u)
    };
    p.rect_filled(half(cur), 0.0, DIM);
    for n in [1u8, 2] {
        let c = if n == cur { Color32::from_rgb(40, 40, 40) } else { DIM };
        label(ui, half(n).center(), Align2::CENTER_CENTER, n, 24.0, u, c);
    }
}

/// Where a tap on `r` landed, if it was tapped this frame.
fn tap_pos(ui: &Ui, r: Rect, name: &str) -> Option<Pos2> {
    let resp = ui.interact(r, Id::new(name), egui::Sense::click());
    resp.clicked().then(|| resp.interact_pointer_pos()).flatten()
}

/// The STEMS panel's keys, measured on OverCue 0.14.6 (unit grid): FULL
/// MIX, the TOGGLE / VOLUME halves, DRUMS / VOCAL / HARMONICS and EQ.  The
/// panel has its own spacing, not the BEAT LOOP slots.  A track with four
/// stems (a stem file, a 4-stem split) gets four narrower keys in the
/// three's span, the same gap apart; EQ stays where it is.
struct StemKeys { full: Rect, toggle: Rect, volume: Rect, stems: Vec<Rect>, eq: Rect }

fn stem_keys(lay: &Layout, n: usize) -> StemKeys {
    let s = lay.screen.height() / ASPECT.y;
    let (x, y) = (lay.screen.min.x, lay.panel[0].min.y - 383.0 * s);
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(Pos2::new(x + x0 * s, y + y0 * s), Pos2::new(x + x1 * s, y + y1 * s));
    // OverCue's three keys: 257–503, 517–763, 777–1023 (246 wide, 14 apart).
    let (x0, x1, gap) = (257.0, 1023.0, 14.0);
    let n = n.max(1);
    let w = (x1 - x0 - gap * (n - 1) as f32) / n as f32;
    StemKeys {
        full: r(18.0, 383.0, 98.0, 467.0),
        toggle: r(116.0, 383.0, 239.0, 423.0),
        volume: r(116.0, 425.0, 239.0, 465.0),
        stems: (0..n).map(|i| { let a = x0 + i as f32 * (w + gap); r(a, 383.0, a + w, 467.0) }).collect(),
        eq: r(1064.0, 383.0, 1208.0, 467.0),
    }
}

/// Stem key faces, flat: lit blue, off grey (the unit's 4-px checker,
/// averaged: Dan found the checker busy, 2026-11-16). A lit key goes dim
/// blue while the playhead is in audio not split yet, where it changes
/// nothing until the stems arrive.
const FACE_LIT: Color32 = Color32::from_rgb(0, 112, 195);
const FACE_LIT_WAITING: Color32 = Color32::from_rgb(0, 58, 100);
const FACE_OFF: Color32 = Color32::from_rgb(42, 42, 42);
const EQ_TEXT: Color32 = Color32::from_rgb(125, 137, 145);

fn face(ui: &Ui, r: Rect, c: Color32) { ui.painter().rect_filled(r, 0.0, c); }

/// The one status line across the stem keys, if any: how far a split has
/// got. (Where the playhead is in audio not split yet, the keys say so by
/// their darker blue; the gap after a jump is a second or so on a fast
/// model, too short to need words.)
pub(crate) fn stems_status(v: &StemsView, _here: bool) -> Option<String> {
    Some(match v.state {
        StemsState::Splitting(p) => format!("SPLITTING {p}%"),
        StemsState::Loading => "LOADING".into(),
        StemsState::Downloading(p) => format!("DOWNLOADING {p}%"),
        StemsState::Preparing => "PREPARING".into(),
        StemsState::NoMemory => "NEEDS MORE MEMORY".into(),
        StemsState::None => "NO STEMS".into(),
        _ => return None,
    })
}

fn stems_volume_id() -> Id { Id::new("cdj3k-stems-volume") }

/// STEMS, as OverCue draws it: FULL MIX, the TOGGLE / VOLUME selector,
/// DRUMS / VOCAL / HARMONICS (or a four-stem track's four keys, named as
/// its file names them) and a grey EQ key (Stems EQ needs a mixer
/// OverCue supports; ours does nothing).  TOGGLE: a tap mutes a stem or
/// brings it back (blue = playing, grey = muted).  VOLUME: each stem is a
/// horizontal fader, the blue filling from the left to its level; a drag
/// moves the level from where it is.  The selector goes back to TOGGLE only
/// when every stem is fully on or off (its label greys until then).
/// Everything is grey and inert until the track's stems are ready.
fn draw_stems_panel(ui: &Ui, ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let ready = snap.stems.state.playable();
    // Is the playhead hearing stems, or audio the split has not reached?
    let here = snap.stems.split_at(snap.position as f64 / snap.total_samples.max(1) as f64);
    let lit = if here { FACE_LIT } else { FACE_LIT_WAITING };
    let mut volume: bool = ctx.data(|d| d.get_temp(stems_volume_id())).unwrap_or(false);
    if !snap.stems.all_on_or_off() { volume = true; }
    let text_c = if ready { TEXT } else { DIM };
    let k = stem_keys(lay, snap.stems.count());

    // FULL MIX
    if tap(ui, k.full, "cdj-stems-full").0 && ready { out.push(Event::Ui(UiEvent::StemsFullMix)); }
    face(ui, k.full, FACE_OFF);
    label(ui, Pos2::new(k.full.center().x, k.full.center().y - 12.0 * u), Align2::CENTER_CENTER, "FULL", 22.0, u, text_c);
    label(ui, Pos2::new(k.full.center().x, k.full.center().y + 12.0 * u), Align2::CENTER_CENTER, "MIX", 22.0, u, text_c);

    // TOGGLE / VOLUME: a tap anywhere on the selector flips it.
    let sel = k.toggle.union(k.volume);
    let can_toggle = snap.stems.all_on_or_off();
    if tap(ui, sel, "cdj-stems-mode").0 && ready && (!volume || can_toggle) {
        ctx.data_mut(|d| d.insert_temp(stems_volume_id(), !volume));
    }
    for (r, name, on) in [(k.toggle, "TOGGLE", !volume), (k.volume, "VOLUME", volume)] {
        face(ui, r, if on && ready { FACE_LIT } else { FACE_OFF });
        let c = if !ready || (name == "TOGGLE" && !can_toggle) { DIM } else { TEXT };
        label(ui, r.center(), Align2::CENTER_CENTER, name, 21.0, u, c);
    }

    // DRUMS / VOCAL / HARMONICS, or the four stems
    for (i, (name, &r)) in snap.stems.labels.iter().zip(&k.stems).enumerate() {
        let g = snap.stems.gains[i];
        if let Some(gain) = stem_touch(ui, r, &format!("cdj-stem{i}"), g, true, !volume, ready) {
            // TOGGLE takes taps only; a drag there changes nothing.
            if volume || gain == 0.0 || gain == 1.0 { out.push(Event::Ui(UiEvent::StemGain { stem: i, gain })); }
        }
        face(ui, r, FACE_OFF);
        if ready && g > 0.0 {
            let fill = if volume { Rect::from_min_max(r.min, Pos2::new(r.min.x + r.width() * g, r.max.y)) } else { r };
            face(ui, fill, lit);
        }
        // A file's own name can be long: smaller type, and never past the key.
        let px = fit_size(ui, name, 22.0 * u, r.width() - 12.0 * u) / u;
        ui.painter().with_clip_rect(r).text(Pos2::new(r.center().x, r.center().y - 6.0 * u), Align2::CENTER_CENTER, name,
                                            FontId::proportional(px * u), if here { text_c } else { DIM });
    }
    let (first, last) = (k.stems[0], *k.stems.last().unwrap_or(&k.stems[0]));

    // First use: one band across the stem keys says the model is being
    // fetched, how far, and that it is a one-time thing.
    if let Some(note) = snap.stems.state.fetch_note() {
        let band = Rect::from_min_max(Pos2::new(first.min.x, first.max.y - 30.0 * u), last.max);
        ui.painter().rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 200));
        if let StemsState::Downloading(pc) = snap.stems.state {
            let fill = Rect::from_min_size(Pos2::new(band.min.x, band.max.y - 4.0 * u), Vec2::new(band.width() * pc as f32 / 100.0, 4.0 * u));
            ui.painter().rect_filled(fill, 0.0, KEY_LIT);
        }
        label(ui, Pos2::new(band.center().x, band.center().y - 2.0 * u), Align2::CENTER_CENTER, note, 17.0, u, TEXT);
    } else if let Some(status) = stems_status(&snap.stems, here) {
        // Otherwise one line across the keys says how the split is going.
        let band = Rect::from_min_max(Pos2::new(first.min.x, first.max.y - 26.0 * u), last.max);
        ui.painter().rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 170));
        if let StemsState::Splitting(pc) = snap.stems.state {
            let fill = Rect::from_min_size(Pos2::new(band.min.x, band.max.y - 3.0 * u), Vec2::new(band.width() * pc as f32 / 100.0, 3.0 * u));
            ui.painter().rect_filled(fill, 0.0, FACE_LIT);
        }
        label(ui, Pos2::new(band.center().x, band.center().y - 1.0 * u), Align2::CENTER_CENTER, &status, 16.0, u, if here { TEXT } else { ORANGE });
    }

    // EQ: grey; Stems EQ comes from a mixer we do not support.
    face(ui, k.eq, FACE_OFF);
    label(ui, k.eq.center(), Align2::CENTER_CENTER, "EQ", 22.0, u, EQ_TEXT);
}

/// BEAT LOOP: eight lengths per page; the running loop's key is lit, and
/// tapping it again ends the loop (the deck's BeatLoop does both).
fn draw_loop_panel(ui: &Ui, ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let pg = page(ctx, Panel::BeatLoop);
    let edge = if pg == 1 { BARS_ORANGE } else { PAGE2_EDGE };
    for (i, (r, beats)) in lay.panel.iter().zip(LOOP_PAGES[pg as usize - 1]).enumerate() {
        if tap(ui, *r, &format!("cdj-loop-{pg}-{i}")).0 {
            out.push(Event::Deck(ControlEvent::BeatLoop { beats, held: false }));
        }
        let lit = snap.loop_active && (snap.loop_beats - beats).abs() < 1e-3;
        ui.painter().rect_filled(*r, 0.0, if lit { BARS_ORANGE } else { PANEL_FACE });
        outline(ui, *r, edge, u);
        label(ui, r.center(), Align2::CENTER_CENTER, beats_label(beats), 26.0, u, TEXT);
    }
    page_switch(ui, ctx, Panel::BeatLoop, lay.page, u);
}

/// BEAT JUMP: four distances per page, each a ◀◀ / ▶▶ pair of keys.
fn draw_jump_panel(ui: &Ui, ctx: &egui::Context, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let pg = page(ctx, Panel::BeatJump);
    let s = lay.screen.height() / ASPECT.y;
    let at = |x: f32| Rect::from_min_max(
        Pos2::new(lay.screen.min.x + x * s, lay.panel[0].min.y),
        Pos2::new(lay.screen.min.x + (x + 114.0) * s, lay.panel[0].max.y),
    );
    for (i, beats) in JUMP_PAGES[pg as usize - 1].iter().copied().enumerate() {
        let x = 127.0 + 262.0 * i as f32;
        for (r, fwd) in [(at(x), false), (at(x + 126.0), true)] {
            if tap(ui, r, &format!("cdj-jump-{pg}-{i}-{fwd}")).0 {
                out.push(Event::Deck(ControlEvent::BeatJump { beats: if fwd { beats } else { -beats } }));
            }
            let p = ui.painter();
            p.rect_filled(r, 0.0, PANEL_FACE);
            outline(ui, r, DIM, u);
            // Direction tab: top-right ◀◀ on the back key, top-left ▶▶ on the forward key.
            let tab = if fwd {
                Rect::from_min_size(r.min, Vec2::new(32.0 * u, 14.0 * u))
            } else {
                Rect::from_min_size(Pos2::new(r.max.x - 32.0 * u, r.min.y), Vec2::new(32.0 * u, 14.0 * u))
            };
            p.rect_filled(tab, 0.0, DIM);
            label(ui, tab.center(), Align2::CENTER_CENTER, if fwd { "▶▶" } else { "◀◀" }, 10.0, u, Color32::from_rgb(40, 40, 40));
            label(ui, r.center(), Align2::CENTER_CENTER, beats_label(beats), 26.0, u, TEXT);
        }
    }
    page_switch(ui, ctx, Panel::BeatJump, lay.page, u);
}

/// The KEY SHIFT panel's keys: −, the readout, RESET under it, +.
struct KeyShiftKeys { minus: Rect, readout: Rect, reset: Rect, plus: Rect }

fn key_shift_keys(lay: &Layout) -> KeyShiftKeys {
    let s = lay.screen.height() / ASPECT.y;
    let (y0, y1) = (lay.panel[0].min.y, lay.panel[0].max.y);
    let at = |x0: f32, x1: f32, a: f32, b: f32| Rect::from_min_max(
        Pos2::new(lay.screen.min.x + x0 * s, a), Pos2::new(lay.screen.min.x + x1 * s, b));
    let mid = y0 + (y1 - y0) * 0.58;
    KeyShiftKeys {
        minus:   at(300.0, 500.0, y0, y1),
        readout: at(530.0, 750.0, y0, mid),
        reset:   at(580.0, 700.0, mid + 3.0 * s, y1),
        plus:    at(780.0, 980.0, y0, y1),
    }
}

/// KEY SHIFT: − and + each move the key a semitone and are labelled with the
/// key they lead to; the middle shows the key and its offset ("Fm +2"), and
/// RESET puts the track back in its own key.  The tempo never moves.
fn draw_key_panel(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let k = key_shift_keys(lay);
    let shift = snap.key_shift;
    let key_at = |n: i8| snap.tags.key.as_deref()
        .and_then(|t| opendeck_analysis::key::Key::shift_name(t, n as i32));
    for (r, step, sign, id) in [(k.minus, -1i8, "−", "cdj-key-minus"), (k.plus, 1, "+", "cdj-key-plus")] {
        let to = (shift + step).clamp(-crate::KEY_SHIFT_MAX, crate::KEY_SHIFT_MAX);
        if tap(ui, r, id).0 && to != shift {
            out.push(Event::Deck(ControlEvent::KeyShift { semitones: to }));
        }
        let p = ui.painter();
        p.rect_filled(r, 0.0, PANEL_FACE);
        outline(ui, r, DIM, u);
        label(ui, Pos2::new(r.min.x + 30.0 * u, r.center().y), Align2::CENTER_CENTER, sign, 34.0, u, TEXT);
        if let Some(name) = key_at(to) {
            label(ui, Pos2::new(r.center().x + 15.0 * u, r.center().y), Align2::CENTER_CENTER, name, 26.0, u, TEXT);
        }
    }
    let now = snap.shown_key().unwrap_or_else(|| "--".into());
    let offset = if shift == 0 { String::new() } else { format!("  {shift:+}") };
    label(ui, k.readout.center(), Align2::CENTER_CENTER, format!("{now}{offset}"), 28.0, u, if shift == 0 { TEXT } else { ORANGE });
    if tap(ui, k.reset, "cdj-key-reset").0 && shift != 0 {
        out.push(Event::Deck(ControlEvent::KeyShift { semitones: 0 }));
    }
    ui.painter().rect_filled(k.reset, 0.0, PANEL_FACE);
    outline(ui, k.reset, DIM, u);
    label(ui, k.reset.center(), Align2::CENTER_CENTER, "RESET", 17.0, u, if shift == 0 { DIM } else { TEXT });
}

// ── INFO ─────────────────────────────────────────────────────────────────────

/// Small line icons standing in for the unit's glyphs (the default font has
/// none of them).
#[derive(Clone, Copy)]
enum Icon { Disc, Person, Building, Bubble, Calendar, Clock, List, Rings }

fn icon(ui: &Ui, kind: Icon, c: Pos2, u: f32) {
    let p = ui.painter();
    let s = Stroke::new(1.5 * u, TEXT);
    let half = 11.0 * u;
    let sq = Rect::from_center_size(c, Vec2::splat(2.0 * half));
    match kind {
        Icon::Disc => {
            p.rect_stroke(sq, 0.0, s);
            p.circle_stroke(c, half * 0.7, s);
            p.circle_stroke(c, half * 0.2, s);
        }
        Icon::Person => {
            p.circle_stroke(Pos2::new(c.x, c.y - half * 0.35), half * 0.4, s);
            p.line_segment([Pos2::new(c.x - half * 0.8, c.y + half), Pos2::new(c.x - half * 0.5, c.y + half * 0.25)], s);
            p.line_segment([Pos2::new(c.x - half * 0.5, c.y + half * 0.25), Pos2::new(c.x + half * 0.5, c.y + half * 0.25)], s);
            p.line_segment([Pos2::new(c.x + half * 0.5, c.y + half * 0.25), Pos2::new(c.x + half * 0.8, c.y + half)], s);
        }
        Icon::Building => {
            let b = Rect::from_center_size(c, Vec2::new(half * 1.4, half * 2.0));
            p.rect_stroke(b, 0.0, s);
            for i in 0..3 { for j in 0..3 {
                p.circle_filled(Pos2::new(b.min.x + b.width() * (0.25 + 0.25 * i as f32), b.min.y + b.height() * (0.25 + 0.2 * j as f32)), 1.2 * u, TEXT);
            } }
        }
        Icon::Bubble => {
            let b = Rect::from_center_size(Pos2::new(c.x, c.y - 2.0 * u), Vec2::new(half * 2.0, half * 1.4));
            p.rect_stroke(b, 2.0 * u, s);
            p.line_segment([Pos2::new(b.min.x + 5.0 * u, b.max.y), Pos2::new(b.min.x + 5.0 * u, b.max.y + 6.0 * u)], s);
        }
        Icon::Calendar => {
            let b = Rect::from_center_size(c, Vec2::new(half * 2.0, half * 1.7));
            p.rect_stroke(b, 0.0, s);
            p.line_segment([Pos2::new(b.min.x, b.min.y + 5.0 * u), Pos2::new(b.max.x, b.min.y + 5.0 * u)], s);
        }
        Icon::Clock => {
            p.circle_stroke(c, half, s);
            p.line_segment([c, Pos2::new(c.x, c.y - half * 0.6)], s);
            p.line_segment([c, Pos2::new(c.x + half * 0.5, c.y)], s);
        }
        Icon::List => {
            p.rect_stroke(sq, 0.0, s);
            for k in 0..3 {
                let y = sq.min.y + sq.height() * (0.3 + 0.2 * k as f32);
                p.circle_filled(Pos2::new(sq.min.x + 5.0 * u, y), 1.3 * u, TEXT);
                p.line_segment([Pos2::new(sq.min.x + 9.0 * u, y), Pos2::new(sq.max.x - 4.0 * u, y)], s);
            }
        }
        Icon::Rings => {
            p.circle_stroke(Pos2::new(c.x - half * 0.3, c.y + half * 0.2), half * 0.65, s);
            p.circle_stroke(Pos2::new(c.x + half * 0.3, c.y - half * 0.2), half * 0.65, s);
        }
    }
}

/// The unit's boxed-text icons (BPM, b#, bps).
fn boxed(ui: &Ui, s: &str, c: Pos2, u: f32) {
    let r = Rect::from_center_size(c, Vec2::new(24.0 * u, 18.0 * u));
    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.5 * u, TEXT));
    label(ui, c, Align2::CENTER_CENTER, s, 10.0, u, TEXT);
}

fn star(ui: &Ui, c: Pos2, r: f32, u: f32) {
    let pts: Vec<Pos2> = (0..10).map(|i| {
        let a = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
        let rr = if i % 2 == 0 { r } else { r * 0.45 };
        Pos2::new(c.x + rr * a.cos(), c.y + rr * a.sin())
    }).collect();
    ui.painter().add(Shape::closed_line(pts, Stroke::new(1.5 * u, TEXT)));
}

/// INFO: the loaded track's details over the top of the screen; the info
/// block and overview stay live under it. Other players' tabs stay dim until
/// their details come over the link.
fn draw_info(ui: &Ui, ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(
        Pos2::new(sc.min.x + x0 * u, sc.min.y + y0 * u), Pos2::new(sc.min.x + x1 * u, sc.min.y + y1 * u));
    let at = |x: f32, y: f32| Pos2::new(sc.min.x + x * u, sc.min.y + y * u);
    let p = ui.painter();
    const BODY: Color32 = Color32::from_rgb(48, 48, 48);
    const RULE: Color32 = Color32::from_rgb(90, 90, 90);

    // Header: INFO, EDIT RATING (no ratings yet: drawn disabled), ✕.
    p.rect_filled(r(0.0, 0.0, 1280.0, 90.0), 0.0, HEADER);
    label(ui, at(45.0, 45.0), Align2::LEFT_CENTER, "INFO", 32.0, u, TEXT);
    let er = r(1022.0, 0.0, 1135.0, 90.0);
    p.rect_filled(er, 0.0, KEY_FACE);
    label(ui, Pos2::new(er.center().x, sc.min.y + 33.0 * u), Align2::CENTER_CENTER, "EDIT", 21.0, u, DIM);
    label(ui, Pos2::new(er.center().x, sc.min.y + 57.0 * u), Align2::CENTER_CENTER, "RATING", 21.0, u, DIM);
    let x = r(1183.0, 22.0, 1230.0, 70.0);
    if tap(ui, x, "cdj-info-close").0 { out.push(Event::Ui(UiEvent::Screen(TopScreen::Info))); }
    p.rect_filled(x, 0.0, Color32::from_rgb(130, 130, 130));
    let xs = Stroke::new(2.0 * u, Color32::from_rgb(40, 40, 40));
    let xi = x.shrink(12.0 * u);
    p.line_segment([xi.left_top(), xi.right_bottom()], xs);
    p.line_segment([xi.right_top(), xi.left_bottom()], xs);

    // Player tabs: ours, and every player heard (bright, with a green mark
    // while it plays); tap one to read what it has loaded.
    let sel_tab = if snap.info_player == 0 { snap.player } else { snap.info_player };
    for n in 1..=6u8 {
        let y = 92.0 + 64.0 * (n - 1) as f32;
        let t = r(0.0, y, 100.0, y + 62.0);
        let peer = snap.peers.iter().find(|q| q.player == n);
        let present = n == snap.player || peer.is_some();
        let sel = n == sel_tab;
        p.rect_filled(t, 0.0, if sel { KEY_LIT } else { Color32::from_rgb(25, 25, 25) });
        let c = if present { TEXT } else { Color32::from_rgb(80, 80, 80) };
        label(ui, Pos2::new(t.center().x, t.min.y + 15.0 * u), Align2::CENTER_CENTER, "PLAYER", 12.0, u, c);
        label(ui, Pos2::new(t.center().x, t.min.y + 40.0 * u), Align2::CENTER_CENTER, n, 28.0, u, c);
        if let Some(q) = peer {
            if q.playing { p.circle_filled(Pos2::new(t.max.x - 12.0 * u, t.min.y + 12.0 * u), 5.0 * u, Color32::from_rgb(0, 220, 60)); }
            else if q.loaded { p.circle_stroke(Pos2::new(t.max.x - 12.0 * u, t.min.y + 12.0 * u), 5.0 * u, Stroke::new(1.5 * u, LABEL)); }
            if q.master { label(ui, Pos2::new(t.max.x - 12.0 * u, t.max.y - 12.0 * u), Align2::CENTER_CENTER, "M", 13.0, u, BARS_ORANGE); }
        }
        if present && tap(ui, t, &format!("cdj-info-tab-{n}")).0 {
            ctx.data_mut(|d| d.insert_temp(Id::new("cdj3k-info-player"), n));
        }
    }
    // What the page shows: our own track, or the selected player's.
    let remote = sel_tab != snap.player;
    let rv = snap.remote_info.as_ref().filter(|_| remote);
    let empty_tags = opendeck_decode::TrackTags::default();
    let tags_ref: &opendeck_decode::TrackTags = if remote { rv.map_or(&empty_tags, |v| &v.tags) } else { snap.tags };
    let title_text: String = if remote { rv.and_then(|v| v.tags.title.clone()).unwrap_or_default() } else { snap.title.to_string() };

    p.rect_filled(r(102.0, 92.0, 1280.0, 475.0), 0.0, BODY);
    let t = tags_ref;
    let dash = |o: &Option<String>| o.clone().unwrap_or_default();

    // Source + artwork, rating, then BPM / key / length / colour.
    let src = r(132.0, 112.0, 222.0, 202.0);
    let tile = if remote {
        match rv { Some(v) => Tile { kind: crate::browser::SourceTile::Link, badge: v.badge }, None => Tile { kind: crate::browser::SourceTile::None, badge: None } }
    } else { loaded_tile() };
    draw_source_tile(ui, snap, src, tile, u);
    draw_art(ui, ctx, t, if remote { "deck-remote" } else { "deck" }, r(222.0, 112.0, 312.0, 202.0));
    for i in 0..5 { star(ui, at(155.0 + 33.0 * i as f32, 237.0), 13.0 * u, u); }
    for y in [262.0, 313.0, 364.0, 415.0] {
        p.line_segment([at(140.0, y), at(312.0, y)], Stroke::new(1.0_f32, RULE));
    }
    boxed(ui, "BPM", at(159.0, 288.0), u);
    let bpm_shown = if remote { rv.and_then(|v| v.bpm) } else { snap.beat_grid.map(|g| g.bpm as f32) };
    if let Some(b) = bpm_shown {
        label(ui, at(185.0, 288.0), Align2::LEFT_CENTER, format!("{b:.1}"), 24.0, u, TEXT);
    }
    boxed(ui, "b#", at(159.0, 338.0), u);
    label(ui, at(185.0, 338.0), Align2::LEFT_CENTER, dash(&t.key), 24.0, u, TEXT);
    icon(ui, Icon::Clock, at(159.0, 390.0), u);
    let len_s = if remote { rv.and_then(|v| v.length_s).map(|l| l as u64) } else { (snap.total_samples > 0).then(|| snap.total_secs().round() as u64) };
    if let Some(secs) = len_s {
        label(ui, at(180.0, 390.0), Align2::LEFT_CENTER, format!("{:02}:{:02}", secs / 60, secs % 60), 30.0, u, TEXT);
    }
    p.circle_filled(at(159.0, 441.0), 11.0 * u, SOURCE_TILE);

    // Title, album, artist across the page.
    let rows: [(Option<Icon>, String); 3] = [
        (None, title_text),
        (Some(Icon::Disc), dash(&t.album)),
        (Some(Icon::Person), dash(&t.artist)),
    ];
    let clip = p.with_clip_rect(r(362.0, 110.0, 1228.0, 262.0));
    for (i, (ic, text)) in rows.iter().enumerate() {
        let y = 135.0 + 51.0 * i as f32;
        match ic {
            Some(k) => icon(ui, *k, at(379.0, y), u),
            None => { label(ui, at(379.0, y), Align2::CENTER_CENTER, "♪", 30.0, u, TEXT); }
        }
        clip.text(at(400.0, y), Align2::LEFT_CENTER, text, FontId::proportional(30.0 * u), TEXT);
        p.line_segment([at(362.0, y + 25.0), at(1228.0, y + 25.0)], Stroke::new(1.0_f32, RULE));
    }

    // Detail columns: genre / label / remixer / original artist; bitrate,
    // comment; date added; release date.
    for (y, k, v) in [(288.0, Icon::Disc, dash(&t.genre)), (338.0, Icon::Building, String::new()),
                      (390.0, Icon::Person, String::new()), (441.0, Icon::Person, String::new())] {
        icon(ui, k, at(379.0, y), u);
        label(ui, at(400.0, y), Align2::LEFT_CENTER, v, 24.0, u, TEXT);
        p.line_segment([at(362.0, y + 25.0), at(650.0, y + 25.0)], Stroke::new(1.0_f32, RULE));
    }
    boxed(ui, "bps", at(716.0, 288.0), u);
    p.line_segment([at(700.0, 313.0), at(860.0, 313.0)], Stroke::new(1.0_f32, RULE));
    icon(ui, Icon::Bubble, at(716.0, 340.0), u);
    p.with_clip_rect(r(740.0, 320.0, 1228.0, 360.0))
        .text(at(740.0, 338.0), Align2::LEFT_CENTER, dash(&t.comment), FontId::proportional(22.0 * u), TEXT);
    icon(ui, Icon::Calendar, at(907.0, 288.0), u);
    p.line_segment([at(893.0, 313.0), at(1003.0, 313.0)], Stroke::new(1.0_f32, RULE));
    icon(ui, Icon::Calendar, at(1067.0, 288.0), u);
    label(ui, at(1090.0, 288.0), Align2::LEFT_CENTER, dash(&t.year), 22.0, u, TEXT);
    p.line_segment([at(1050.0, 313.0), at(1228.0, 313.0)], Stroke::new(1.0_f32, RULE));
}

// ── List screens (BROWSE, TAG LIST, UTILITY) ─────────────────────────────────

const ROW_H: f32 = 48.0;
const ROWS: usize = 10;
const ROW_GREY: Color32 = Color32::from_rgb(38, 38, 38);
const PANE_HEAD: Color32 = Color32::from_rgb(58, 58, 58);
const COLUMN: Color32 = Color32::from_rgb(55, 55, 55);
/// SOURCE rows and info panel ground; the highlighted row.
const PANE: Color32 = Color32::from_rgb(35, 35, 35);
const SEL_BLUE: Color32 = Color32::from_rgb(0, 125, 225);
/// A track already played this session, in BROWSE lists.
const PLAYED: Color32 = Color32::from_rgb(0, 255, 0);

#[derive(Clone, Copy, PartialEq)]
enum RowIcon { Folder, Track, Person, Disc, Key, List, History, None }

/// A track row's ♪, with OverCue's small "S" low on its left when the track
/// has prepared stems (as the unit marks them with OverCue installed).
fn track_icon(ui: &Ui, c: Pos2, stems: bool, u: f32) {
    label(ui, c, Align2::CENTER_CENTER, "♪", 26.0, u, TEXT);
    if stems { label(ui, Pos2::new(c.x - 13.0 * u, c.y + 4.0 * u), Align2::CENTER_CENTER, "S", 15.0, u, TEXT); }
}

/// One row of a list: icon, text, and an optional right-hand value.
struct Row<'a> { icon: RowIcon, text: &'a str, value: Option<String>, tagged: bool, played: bool, stems: bool }

/// The status strip every list screen keeps at the bottom: PLAYER, time,
/// the overview (the shader draws it into `lay.strip_overview`), MT, range,
/// tempo and BPM.
fn draw_status_strip(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(
        Pos2::new(sc.min.x + x0 * u, sc.min.y + y0 * u), Pos2::new(sc.min.x + x1 * u, sc.min.y + y1 * u));
    let p = ui.painter();
    p.line_segment([Pos2::new(sc.min.x, sc.min.y + 629.0 * u), Pos2::new(sc.max.x, sc.min.y + 629.0 * u)], Stroke::new(2.0 * u, HEADER));
    let pl = r(20.0, 643.0, 80.0, 703.0);
    outline(ui, pl, BOX, u);
    label(ui, Pos2::new(pl.center().x, pl.min.y + 12.0 * u), Align2::CENTER_CENTER, "PLAYER", 10.0, u, TEXT);
    label(ui, Pos2::new(pl.center().x, pl.min.y + 38.0 * u), Align2::CENTER_CENTER, snap.player, 32.0, u, TEXT);
    let secs = if snap.remain_mode { snap.remaining_secs() } else { snap.elapsed_secs() };
    label(ui, Pos2::new(sc.min.x + 100.0 * u, sc.min.y + 682.0 * u), Align2::LEFT_CENTER,
          format!("{:02}:{:02}", (secs / 60.0) as u64, (secs % 60.0) as u64), 50.0, u, TEXT);
    needle_touch(ui, lay.strip_overview, out);
    if snap.total_samples > 0 {
        let ov = lay.strip_overview;
        for i in 0..=10 {
            let x = ov.min.x + ov.width() * i as f32 / 10.0;
            let tall = i % 2 == 0;
            p.line_segment([Pos2::new(x, ov.max.y + 2.0 * u), Pos2::new(x, ov.max.y + if tall { 10.0 } else { 6.0 } * u)],
                           Stroke::new(if tall { 2.0 } else { 1.0 } * u, if tall { TEXT } else { DIM }));
        }
    }
    if snap.key_lock {
        let mt = r(915.0, 644.0, 985.0, 666.0);
        outline(ui, mt, ORANGE, u);
        label(ui, mt.center(), Align2::CENTER_CENTER, "MT", 17.0, u, ORANGE);
    }
    let rg = r(1000.0, 644.0, 1055.0, 668.0);
    p.rect_filled(rg, 0.0, ORANGE);
    label(ui, rg.center(), Align2::CENTER_CENTER, Settings::range_label(snap.tempo_range), 18.0, u, TEXT);
    let pct = snap.tempo_percent();
    let digits = if pct.abs() < 0.005 { "0.00".to_string() } else { format!("{:+.2}", pct) };
    let pc = label(ui, Pos2::new(sc.min.x + 1116.0 * u, sc.min.y + 703.0 * u), Align2::RIGHT_BOTTOM, "%", 16.0, u, TEXT);
    label(ui, Pos2::new(pc.min.x - 2.0 * u, sc.min.y + 706.0 * u), Align2::RIGHT_BOTTOM, digits, 30.0, u, TEXT);
    let bb = r(1133.0, 643.0, 1260.0, 703.0);
    outline(ui, bb, if snap.master { ORANGE } else { BOX }, u);
    label(ui, Pos2::new(bb.min.x + 6.0 * u, bb.min.y + 8.0 * u), Align2::LEFT_CENTER, "BPM", 10.0, u, TEXT);
    if let Some(bpm) = snap.bpm() {
        let t = (bpm * 10.0).round() as u64;
        let c = if snap.master { ORANGE } else { TEXT };
        let dec = label(ui, Pos2::new(bb.max.x - 8.0 * u, bb.max.y - 6.0 * u), Align2::RIGHT_BOTTOM, format!(".{}", t % 10), 24.0, u, c);
        label(ui, Pos2::new(dec.min.x, bb.max.y - 2.0 * u), Align2::RIGHT_BOTTOM, t / 10, 44.0, u, c);
    }
}

/// The header of a list screen: source tile, ← BACK, the title with its icon.
/// The linked stick last browsed (player, colour), for the source tile of the
/// screens that are not about one stick (TAG LIST, UTILITY).
static SOURCE_BADGE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LOADED_TILE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn pack(b: Option<(u8, u8)>, kind: crate::browser::SourceTile) -> u32 {
    use crate::browser::SourceTile as K;
    let k = match kind { K::None => 0u32, K::Folder => 1, K::Usb => 2, K::Link => 3, K::Catalog => 4 };
    k << 24 | b.map_or(0, |(p, c)| 1 << 16 | (p as u32) << 8 | c as u32)
}
pub fn set_source_badge(b: Option<(u8, u8)>, kind: crate::browser::SourceTile) {
    SOURCE_BADGE.store(pack(b, kind), std::sync::atomic::Ordering::Relaxed);
}
/// The loaded track's source, for the playback screen's tile.
pub fn set_loaded_tile(b: Option<(u8, u8)>, kind: crate::browser::SourceTile) {
    LOADED_TILE.store(pack(b, kind), std::sync::atomic::Ordering::Relaxed);
}
fn cached_tile() -> Tile { unpack(SOURCE_BADGE.load(std::sync::atomic::Ordering::Relaxed)) }
fn loaded_tile() -> Tile { unpack(LOADED_TILE.load(std::sync::atomic::Ordering::Relaxed)) }
fn unpack(v: u32) -> Tile {
    use crate::browser::SourceTile as K;
    let kind = match v >> 24 { 1 => K::Folder, 2 => K::Usb, 3 => K::Link, 4 => K::Catalog, _ => K::None };
    Tile { kind, badge: (v >> 16 & 0xff != 0).then_some((((v >> 8) & 0xff) as u8, (v & 0xff) as u8)) }
}
/// What the source tile shows.
#[derive(Clone, Copy)]
struct Tile { kind: crate::browser::SourceTile, badge: Option<(u8, u8)> }

/// The source tile at the top left: tinted with the stick's colour label, its
/// player number in the corner.
fn draw_source_tile(ui: &Ui, _snap: &DeckSnapshot, s: Rect, t: Tile, u: f32) {
    use crate::browser::SourceTile as K;
    let badge = t.badge;
    let p = ui.painter();
    if t.kind == K::None {
        p.rect_filled(s, 0.0, Color32::from_rgb(40, 40, 40));
        return;
    }
    if t.kind == K::Folder {
        p.rect_filled(s, 0.0, SOURCE_TILE);
        folder(ui, Pos2::new(s.center().x, s.min.y + 38.0 * u), u * 1.5, TEXT);
        label(ui, Pos2::new(s.center().x, s.min.y + 66.0 * u), Align2::CENTER_CENTER, "FOLDER", 17.0, u, TEXT);
        return;
    }
    p.rect_filled(s, 0.0, badge.and_then(|(_, c)| stick_color(c)).unwrap_or(SOURCE_TILE));
    if let Some((n, _)) = badge {
        let bd = Rect::from_min_size(Pos2::new(s.min.x + 2.0 * u, s.min.y + 2.0 * u), Vec2::splat(22.0 * u));
        p.rect_filled(bd, 0.0, Color32::BLACK);
        outline(ui, bd, TEXT, u);
        label(ui, bd.center(), Align2::CENTER_CENTER, n, 15.0, u, TEXT);
    }
    let (name, glyph) = match t.kind { K::Link => ("LINK", "▣"), K::Catalog => ("ONLINE", "♪"), _ => ("USB", "▣") };
    label(ui, Pos2::new(s.center().x, s.min.y + 66.0 * u), Align2::CENTER_CENTER, name, 18.0, u, TEXT);
    label(ui, Pos2::new(s.center().x, s.min.y + 38.0 * u), Align2::CENTER_CENTER, glyph, 24.0, u, TEXT);
}

fn draw_list_header(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, title: &str, folder_icon: bool, tile: Tile, u: f32, out: &mut Vec<Event>) {
    let p = ui.painter();
    p.rect_filled(lay.header, 0.0, HEADER);
    let s = lay.source;
    draw_source_tile(ui, snap, s, tile, u);
    let back = Rect::from_min_max(Pos2::new(lay.screen.min.x + 121.0 * u, lay.screen.min.y + 21.0 * u),
                                  Pos2::new(lay.screen.min.x + 169.0 * u, lay.screen.min.y + 69.0 * u));
    if tap(ui, back, "cdj-list-back").0 { out.push(Event::Deck(ControlEvent::Back)); }
    p.rect_filled(back, 0.0, Color32::from_rgb(35, 35, 35));
    outline(ui, back, Color32::from_rgb(100, 100, 100), u);
    // ← (drawn; the default font has no arrow glyph)
    let (c, a) = (back.center(), 11.0 * u);
    let st = Stroke::new(2.5 * u, TEXT);
    ui.painter().line_segment([Pos2::new(c.x - a, c.y), Pos2::new(c.x + a, c.y)], st);
    ui.painter().line_segment([Pos2::new(c.x - a, c.y), Pos2::new(c.x - a * 0.3, c.y - a * 0.7)], st);
    ui.painter().line_segment([Pos2::new(c.x - a, c.y), Pos2::new(c.x - a * 0.3, c.y + a * 0.7)], st);
    let x = lay.screen.min.x + 190.0 * u;
    let y = lay.screen.min.y + 45.0 * u;
    let tx = if folder_icon {
        folder(ui, Pos2::new(x + 9.0 * u, y), u, TEXT);
        x + 30.0 * u
    } else { x };
    ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(tx, lay.screen.min.y), Pos2::new(lay.screen.min.x + 1000.0 * u, lay.screen.min.y + 90.0 * u)))
        .text(Pos2::new(tx, y), Align2::LEFT_CENTER, title, FontId::proportional(32.0 * u), TEXT);
}

fn folder(ui: &Ui, c: Pos2, u: f32, col: Color32) {
    let b = Rect::from_center_size(Pos2::new(c.x, c.y + 1.0 * u), Vec2::new(18.0 * u, 13.0 * u));
    ui.painter().rect_filled(b, 1.0, col);
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(b.min.x, b.min.y - 3.0 * u), Vec2::new(8.0 * u, 4.0 * u)), 1.0, col);
}

/// The tags of a file highlighted in BROWSE, read once per highlighted file
/// (a metadata probe, no decoding) and kept in egui memory.
fn browse_tags(ctx: &egui::Context, path: &std::path::Path) -> Option<opendeck_decode::TrackTags> {
    let id = Id::new("cdj3k-browse-tags");
    if let Some((p, t)) = ctx.data(|d| d.get_temp::<(std::path::PathBuf, Option<opendeck_decode::TrackTags>)>(id)) {
        if p == path { return t; }
    }
    let t = opendeck_decode::SymphoniaDecoder::open(path).ok().map(|d| d.tags().clone());
    ctx.data_mut(|d| d.insert_temp(id, (path.to_path_buf(), t.clone())));
    t
}

/// The category column at the left (only the categories the source has).
fn draw_categories(ui: &Ui, lay: &Layout, cats: &[&str], u: f32) {
    let sc = lay.screen;
    let col = Rect::from_min_max(Pos2::new(sc.min.x, sc.min.y + 92.0 * u), Pos2::new(sc.min.x + 90.0 * u, sc.min.y + 628.0 * u));
    ui.painter().rect_filled(col, 0.0, COLUMN);
    for (i, c) in cats.iter().enumerate() {
        let t = Rect::from_min_size(Pos2::new(col.min.x, col.min.y + 2.0 * u + 68.0 * u * i as f32), Vec2::new(90.0 * u, 66.0 * u));
        ui.painter().rect_filled(t, 0.0, if i == 0 { Color32::from_rgb(85, 85, 85) } else { COLUMN });
        folder(ui, Pos2::new(t.center().x, t.min.y + 24.0 * u), u, TEXT);
        label(ui, Pos2::new(t.center().x, t.min.y + 52.0 * u), Align2::CENTER_CENTER, *c, 13.0, u, TEXT);
    }
}

/// A list pane: header bar, then up to [`ROWS`] rows scrolled to keep
/// `selected` in view. Tapping a row selects it; tapping the selected row
/// loads it (the rotary's press).
fn draw_list(ui: &Ui, pane: Rect, head: &str, rows: &[Row], selected: usize, empty: &str, u: f32, out: Option<&mut Vec<Event>>) {
    draw_list_lit(ui, pane, head, rows, selected, true, empty, u, out)
}

/// As [`draw_list`]; `lit` false keeps the list where `selected` puts it but
/// draws no highlight (the category column has it), and a tapped row takes
/// the highlight back into the list.
fn draw_list_lit(ui: &Ui, pane: Rect, head: &str, rows: &[Row], selected: usize, lit: bool, empty: &str, u: f32, out: Option<&mut Vec<Event>>) {
    draw_list_from(ui, pane, head, rows, selected, lit, list_first(pane, u, selected, rows.len()), empty, u, out)
}

/// Where a list's `k`th row on show is drawn, and so where it is clicked:
/// the one place that says.  `None` past the last that fits the pane (at
/// most [`ROWS`]).
fn list_row(pane: Rect, u: f32, k: usize) -> Option<Rect> {
    let y = pane.min.y + 60.0 * u + ROW_H * u * k as f32;
    let r = Rect::from_min_size(Pos2::new(pane.min.x, y), Vec2::new(pane.width(), ROW_H * u));
    (k < ROWS && r.max.y <= pane.max.y + 1.0).then_some(r)
}

/// How many rows fit a list's pane.
fn list_shown(pane: Rect, u: f32) -> usize { (0..ROWS).take_while(|&k| list_row(pane, u, k).is_some()).count().max(1) }

/// The first row on show with the highlight on `selected`: it is kept
/// mid-list, short of the ends (usize::MAX = nothing highlighted, a preview
/// pane).  By the rows that fit, so the last one can be reached.
fn list_first(pane: Rect, u: f32, selected: usize, len: usize) -> usize {
    if selected == usize::MAX { 0 } else { selected.saturating_sub(ROWS / 2).min(len.saturating_sub(list_shown(pane, u))) }
}

/// As [`draw_list_lit`], scrolled to have `first` on top.
fn draw_list_from(ui: &Ui, pane: Rect, head: &str, rows: &[Row], selected: usize, lit: bool, first: usize, empty: &str, u: f32, out: Option<&mut Vec<Event>>) {
    let p = ui.painter();
    let hb = Rect::from_min_size(pane.min, Vec2::new(pane.width(), 60.0 * u));
    p.rect_filled(hb, 0.0, PANE_HEAD);
    label(ui, Pos2::new(hb.min.x + 11.0 * u, hb.center().y), Align2::LEFT_CENTER, head, 21.0, u, LABEL);
    let shown = list_shown(pane, u);
    let mut out = out;
    for k in 0..shown {
        let Some(rr) = list_row(pane, u, k) else { break };
        let i = first + k;
        let sel = lit && i == selected && i < rows.len();
        p.rect_filled(rr, 0.0, if sel { KEY_LIT } else if k % 2 == 0 { ROW_GREY } else { BG });
        let Some(row) = rows.get(i) else { continue };
        if let Some(out) = out.as_deref_mut() {
            if tap(ui, rr, &format!("cdj-row-{head}-{i}")).0 {
                if !lit { out.push(Event::Ui(UiEvent::BrowseRow(i))); }
                else if sel { out.push(Event::Deck(ControlEvent::Load)); }
                else { out.push(Event::Deck(ControlEvent::BrowseEncoderDelta { delta: i as i32 - selected as i32 })); }
            }
        }
        let cy = rr.center().y;
        match row.icon {
            RowIcon::Folder => folder(ui, Pos2::new(rr.min.x + 22.0 * u, cy), u, TEXT),
            RowIcon::Track => track_icon(ui, Pos2::new(rr.min.x + 22.0 * u, cy), row.stems, u),
            RowIcon::Person => icon(ui, Icon::Person, Pos2::new(rr.min.x + 22.0 * u, cy), u),
            RowIcon::Disc => icon(ui, Icon::Disc, Pos2::new(rr.min.x + 22.0 * u, cy), u),
            RowIcon::Key => boxed(ui, "b#", Pos2::new(rr.min.x + 22.0 * u, cy), u),
            RowIcon::List => icon(ui, Icon::List, Pos2::new(rr.min.x + 22.0 * u, cy), u),
            RowIcon::History => {
                let c = Pos2::new(rr.min.x + 22.0 * u, cy);
                icon(ui, Icon::List, c, u);
                ui.painter().circle_filled(Pos2::new(c.x + 8.0 * u, c.y + 8.0 * u), 6.0 * u, BG);
                ui.painter().circle_stroke(Pos2::new(c.x + 8.0 * u, c.y + 8.0 * u), 5.0 * u, Stroke::new(1.5 * u, TEXT));
            }
            RowIcon::None => {}
        }
        let tx = if row.icon == RowIcon::None { 14.0 } else { 45.0 };
        let right = if let Some(v) = &row.value {
            label(ui, Pos2::new(rr.max.x - 14.0 * u, cy), Align2::RIGHT_CENTER, v, 24.0, u, TEXT).min.x - 12.0 * u
        } else { rr.max.x - 10.0 * u };
        scroll_text(ui, Rect::from_min_max(Pos2::new(rr.min.x, rr.min.y), Pos2::new(right, rr.max.y)), rr.min.x + tx * u, cy,
                    row.text, FontId::proportional(27.0 * u), if row.played { PLAYED } else { TEXT }, sel, u);
        if row.tagged {
            p.circle_filled(Pos2::new(right - 6.0 * u, cy), 5.0 * u, BARS_ORANGE);
        }
    }
    if rows.is_empty() {
        label(ui, Pos2::new(pane.center().x, hb.max.y + 60.0 * u), Align2::CENTER_CENTER, empty, 22.0, u, DIM);
    }
    // Scroll position along the right edge.
    if rows.len() > shown {
        let track = Rect::from_min_max(Pos2::new(pane.max.x - 5.0 * u, hb.max.y), Pos2::new(pane.max.x, pane.max.y));
        let h = track.height() * shown as f32 / rows.len() as f32;
        let y0 = track.min.y + (track.height() - h) * first as f32 / (rows.len() - shown) as f32;
        p.rect_filled(Rect::from_min_size(Pos2::new(track.min.x, y0), Vec2::new(track.width(), h)), 0.0, DIM);
    }
}

/// "0.7" GB, as the SOURCE info panel shows sizes.
fn size_text(bytes: u64) -> (String, &'static str) {
    // Always GB, one decimal: the unit shows a 768 MB stick as "0.7 GB".
    (format!("{:.1}", bytes as f64 / 1e9), "GB")
}

/// A source's total/free bytes, read at most every two seconds per path.
fn cached_space(ctx: &egui::Context, path: &std::path::Path) -> Option<(u64, u64)> {
    let id = Id::new(("cdj3k-space", path));
    let now = ctx.input(|i| i.time);
    if let Some((t, v)) = ctx.data(|d| d.get_temp::<(f64, Option<(u64, u64)>)>(id)) {
        if now - t < 2.0 { return v; }
    }
    let v = crate::browser::disk_space(path);
    ctx.data_mut(|d| d.insert_temp(id, (now, v)));
    v
}

/// SOURCE: one 90 px row per medium (icon tile + name, "Loaded" on the
/// source of the loaded track), and the highlighted source's details on the
/// right. Measured from the unit's SOURCE screen.
fn draw_source(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, b: &Browser, cursor: usize,
               loaded: Option<&crate::browser::Load>, u: f32, out: &mut Vec<Event>) {
    use crate::browser::SourceKind;
    let sc = lay.screen;
    let at = |x: f32, y: f32| Pos2::new(sc.min.x + x * u, sc.min.y + y * u);
    let p = ui.painter();
    p.rect_filled(Rect::from_min_max(at(0.0, 0.0), at(1280.0, 628.0)), 0.0, HEADER);
    label(ui, at(36.0, 45.0), Align2::LEFT_CENTER, "SOURCE", 34.0, u, TEXT);

    let rows = b.sources();
    const PITCH: f32 = 92.0;
    let visible = 6usize;
    let first = cursor.saturating_sub(visible - 1);
    let green = Color32::from_rgb(0, 255, 0);
    for k in 0..visible {
        let y = 91.0 + PITCH * k as f32;
        let bottom = (y + 90.0).min(628.0);
        let row = Rect::from_min_max(at(0.0, y), at(928.0, bottom));
        let i = first + k;
        let sel = i == cursor && i < rows.len();
        p.rect_filled(row, 0.0, if sel { SEL_BLUE } else { PANE });
        let Some(r) = rows.get(i) else { continue };
        if tap(ui, row, &format!("cdj-source-{i}")).0 {
            out.push(Event::Deck(if sel { ControlEvent::Load }
                                 else { ControlEvent::BrowseEncoderDelta { delta: i as i32 - cursor as i32 } }));
        }
        // Icon tile (inset by the selection border when highlighted).
        let tile = Rect::from_min_max(at(0.0, y), at(90.0, bottom));
        p.rect_filled(if sel { tile.shrink(2.0 * u) } else { tile }, 0.0, r.info.as_ref().and_then(|i| stick_color(i.color)).unwrap_or(SOURCE_TILE));
        let c = Pos2::new(tile.center().x, tile.min.y + 33.0 * u);
        let kind = match r.kind { SourceKind::Local => "FOLDER", SourceKind::Usb => "USB", SourceKind::Link if r.rekordbox => "PC", SourceKind::Link => "LINK", SourceKind::Catalog => "ONLINE" };
        match r.kind {
            SourceKind::Local => folder(ui, c, u * 1.2, TEXT),
            SourceKind::Usb => usb_icon(ui, c, u),
            SourceKind::Link => { label(ui, c, Align2::CENTER_CENTER, "▣", 24.0, u, TEXT); }
            SourceKind::Catalog => { label(ui, c, Align2::CENTER_CENTER, "♪", 24.0, u, TEXT); }
        }
        label(ui, Pos2::new(tile.center().x, tile.min.y + 64.0 * u), Align2::CENTER_CENTER, kind, 17.0, u, TEXT);
        if let Some(n) = r.player {
            let badge = Rect::from_min_size(at(2.0, y + 2.0), Vec2::splat(22.0 * u));
            p.rect_filled(badge, 0.0, Color32::BLACK);
            outline(ui, badge, TEXT, u);
            label(ui, badge.center(), Align2::CENTER_CENTER, n, 15.0, u, TEXT);
        }
        let held = loaded.is_some_and(|l| r.holds(l));
        let cy = row.center().y;
        p.with_clip_rect(Rect::from_min_max(at(100.0, y), at(700.0, bottom)))
            .text(Pos2::new(sc.min.x + 116.0 * u, cy), Align2::LEFT_CENTER, &r.label, FontId::proportional(30.0 * u), if held { green } else { TEXT });
        if held {
            // [ Loaded ] — corner brackets, not a full box.
            let bx = Rect::from_min_max(Pos2::new(sc.min.x + 710.0 * u, cy - 25.0 * u), Pos2::new(sc.min.x + 850.0 * u, cy + 25.0 * u));
            let st = Stroke::new(1.5 * u, Color32::from_rgb(75, 75, 75));
            for x in [bx.min.x, bx.max.x] {
                let d = if x == bx.min.x { 8.0 * u } else { -8.0 * u };
                p.line_segment([Pos2::new(x, bx.min.y), Pos2::new(x, bx.max.y)], st);
                p.line_segment([Pos2::new(x, bx.min.y), Pos2::new(x + d, bx.min.y)], st);
                p.line_segment([Pos2::new(x, bx.max.y), Pos2::new(x + d, bx.max.y)], st);
            }
            label(ui, bx.center(), Align2::CENTER_CENTER, "Loaded", 26.0, u, green);
        }
        if sel {
            let (cx, a) = (sc.min.x + 873.0 * u, 9.0 * u);
            let st = Stroke::new(3.0 * u, TEXT);
            p.line_segment([Pos2::new(cx - a * 0.5, cy - a), Pos2::new(cx + a * 0.5, cy)], st);
            p.line_segment([Pos2::new(cx + a * 0.5, cy), Pos2::new(cx - a * 0.5, cy + a)], st);
        }
    }

    // Right panel: the highlighted source's details.
    let pane = Rect::from_min_max(at(930.0, 91.0), at(1280.0, 628.0));
    p.rect_filled(pane, 0.0, PANE);
    if let Some(r) = rows.get(cursor) {
        let counts = r.path.as_deref().and_then(|root| b.rekordbox_counts(root));
        // A linked player reports its own counts, date and sizes.
        let (songs, lists) = match (&r.info, counts) {
            (Some(i), _) => (i.tracks.to_string(), i.playlists.to_string()),
            (None, Some((s, l))) => (s.to_string(), l.to_string()),
            (None, None) if r.rekordbox => ("-".into(), "-".into()),
            (None, None) => ("0".into(), "0".into()),
        };
        let space = match &r.info {
            Some(i) if i.total > 0 => Some((i.total, i.free)),
            _ => r.path.as_deref().and_then(|root| cached_space(ui.ctx(), root)),
        };
        let line = |y: f32, name: &str, value: Option<(String, &str)>| {
            label(ui, at(949.0, y), Align2::LEFT_CENTER, name, 17.0, u, LABEL);
            if let Some((v, unit)) = value {
                let right = if unit.is_empty() { at(1255.0, y + 2.0) } else {
                    label(ui, at(1255.0, y + 8.0), Align2::RIGHT_CENTER, unit, 20.0, u, LABEL).left_center() - Vec2::new(6.0 * u, 6.0 * u)
                };
                label(ui, right, Align2::RIGHT_CENTER, v, 28.0, u, TEXT);
            }
            ui.painter().line_segment([at(949.0, y + 22.0), at(1260.0, y + 22.0)], Stroke::new(1.0_f32, Color32::BLACK));
        };
        line(120.0, "Songs", Some((songs, "")));
        line(166.0, "Playlists", Some((lists, "")));
        line(219.0, "Date", r.info.as_ref().filter(|i| !i.date.is_empty()).map(|i| (i.date.clone(), "")));
        if let Some((total, free)) = space {
            let (t, tu) = size_text(total);
            let (f, fu) = size_text(free);
            line(270.0, "Total", Some((t, tu)));
            line(322.0, "Available", Some((f, fu)));
        } else {
            line(270.0, "Total", None);
            line(322.0, "Available", None);
        }
    }
    draw_status_strip(ui, snap, lay, u, out);
}

/// Tags of a local file, read once per path and kept in egui memory (the
/// LOAD PREVIOUS TRACK rows each keep their own).
fn tags_at(ctx: &egui::Context, path: &std::path::Path) -> Option<opendeck_decode::TrackTags> {
    let id = Id::new(("cdj3k-tags", path));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<opendeck_decode::TrackTags>>(id)) { return t; }
    let t = opendeck_decode::SymphoniaDecoder::open(path).ok().map(|d| d.tags().clone());
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// What a history row says: the title tag, else the file name without its
/// extension, else what the source called it.
fn load_title(ctx: &egui::Context, l: &crate::browser::Load) -> (String, Option<opendeck_decode::TrackTags>) {
    use crate::browser::Load;
    let stem = |p: &std::path::Path| p.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_string();
    match l {
        Load::Local { path, .. } => {
            let tags = tags_at(ctx, path);
            (tags.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| stem(path)), tags)
        }
        Load::Link { rel_path, .. } => (stem(std::path::Path::new(rel_path)), None),
        Load::Db { title, .. } => (title.clone(), None),
        Load::Catalog { title, .. } => (title.clone(), None),
    }
}

/// LOAD PREVIOUS TRACK: the pop-up over the right of the waveform screen
/// (568×464 at x 712), 50 px rows of cover + title, newest first, with the
/// two empty value columns the unit draws. Tap a row to highlight it, tap
/// it again to load.
fn draw_history(ui: &Ui, ctx: &egui::Context, lay: &Layout, items: &[crate::browser::Load], cursor: Option<usize>, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    let at = |x: f32, y: f32| Pos2::new(sc.min.x + x * u, sc.min.y + y * u);
    let p = ui.painter();
    let frame = Rect::from_min_max(at(712.0, 0.0), at(1280.0, 464.0));
    p.rect_filled(frame, 0.0, Color32::BLACK);
    let grey = Color32::from_rgb(128, 128, 128);
    p.rect_filled(Rect::from_min_max(at(714.0, 2.0), at(1278.0, 60.0)), 0.0, Color32::from_rgb(75, 75, 75));
    label(ui, at(735.0, 32.0), Align2::LEFT_CENTER, "LOAD PREVIOUS TRACK", 20.0, u, Color32::from_rgb(200, 200, 200));
    const ROW: f32 = 50.0;
    const SHOWN: usize = 8;
    let sel = cursor.unwrap_or(usize::MAX);
    let first = if sel == usize::MAX { 0 } else { sel.saturating_sub(SHOWN - 1) };
    for k in 0..SHOWN {
        let y = 60.0 + ROW * k as f32;
        let rr = Rect::from_min_max(at(714.0, y), at(1278.0, (y + ROW).min(462.0)));
        let i = first + k;
        let lit = i == sel && i < items.len();
        p.rect_filled(rr, 0.0, if lit { SEL_BLUE } else if k % 2 == 0 { HEADER } else { Color32::BLACK });
        let Some(l) = items.get(i) else { continue };
        if tap(ui, rr, &format!("cdj-history-{i}")).0 {
            out.push(Event::Deck(if lit { ControlEvent::Load } else {
                ControlEvent::BrowseEncoderDelta { delta: if sel == usize::MAX { 1 } else { i as i32 - sel as i32 } }
            }));
            // The first tap from "nothing highlighted" lands on row 0; step on.
            if sel == usize::MAX && i > 0 { out.push(Event::Deck(ControlEvent::BrowseEncoderDelta { delta: i as i32 })); }
        }
        let (title, tags) = load_title(ctx, l);
        let art = Rect::from_min_size(at(714.0, y), Vec2::splat(ROW * u));
        let slot = format!("hist-{i}");
        match tags.as_ref() {
            Some(t) => draw_art(ui, ctx, t, &slot, art),
            None => draw_art(ui, ctx, &Default::default(), &slot, art),
        }
        let cy = rr.center().y;
        label(ui, Pos2::new(sc.min.x + 784.0 * u, cy), Align2::CENTER_CENTER, "♪", 26.0, u, TEXT);
        p.with_clip_rect(Rect::from_min_max(at(798.0, y), at(1090.0, y + ROW)))
            .text(Pos2::new(sc.min.x + 798.0 * u, cy), Align2::LEFT_CENTER, title, FontId::proportional(27.0 * u), TEXT);
    }
    // Column rules and the frame.
    for x in [1093.0, 1193.0] {
        p.line_segment([at(x, 60.0), at(x, 462.0)], Stroke::new(1.0 * u, grey));
    }
    p.rect_stroke(frame.shrink(1.0 * u), 0.0, Stroke::new(2.0 * u, grey));
    if items.is_empty() {
        label(ui, at(996.0, 120.0), Align2::CENTER_CENTER, "— no earlier tracks —", 20.0, u, DIM);
    }
}

/// The USB plug glyph on a source tile.
fn usb_icon(ui: &Ui, c: Pos2, u: f32) {
    let p = ui.painter();
    let body = Rect::from_center_size(Pos2::new(c.x, c.y + 4.0 * u), Vec2::new(14.0 * u, 18.0 * u));
    p.rect_stroke(body, 1.0, Stroke::new(2.0 * u, TEXT));
    let plug = Rect::from_center_size(Pos2::new(c.x, c.y - 9.0 * u), Vec2::new(10.0 * u, 8.0 * u));
    p.rect_stroke(plug, 0.0, Stroke::new(1.5 * u, TEXT));
}

/// BROWSE: the source's lists, two panes. The right pane shows what LOAD on
/// the highlighted row would act on: a track's details and a LOAD key.
fn draw_browse(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, b: &Browser, tags: &TagList, u: f32, out: &mut Vec<Event>) {
    let stems_on = snap.stems.state != StemsState::Off;   // OverCue's "S" mark only with MENU → STEMS on
    use crate::browser::RbField;
    if b.in_search() { return draw_search(ui, snap, lay, b, tags, u, out); }
    let sc = lay.screen;
    let cats = b.rb_categories();
    let names = b.rb_names_field();
    // rekordbox: name rows get their category's icon; playlist folders a list.
    let dir_icon = match names {
        Some(RbField::Artist) => RowIcon::Person,
        Some(RbField::Album) => RowIcon::Disc,
        Some(RbField::Key) => RowIcon::Key,
        None if b.on_rb_history() => RowIcon::History,
        None if cats.is_some() => RowIcon::List,
        None => RowIcon::Folder,
    };
    let rows: Vec<Row> = b.entries().iter().map(|e| Row {
        icon: if e.is_dir { dir_icon } else { RowIcon::Track }, text: &e.name, value: None,
        tagged: e.load().map_or(false, |l| tags.contains(l)),
        played: e.load().map_or(false, |l| b.was_played(l)),
        stems: stems_on && e.load().is_some_and(|l| b.has_stems(l)),
    }).collect();
    // The unit titles a category's name list BROWSE, a track list by its name.
    let title = if names.is_some() || b.on_rb_history() || b.idle() { "BROWSE".to_string() } else { b.title() };
    draw_list_header(ui, snap, lay, &title, cats.is_none(), Tile { kind: b.source_kind(), badge: b.source_badge() }, u, out);
    let bar = !b.playlist_only();
    let lx = if bar { 92.0 } else { 0.0 };
    match &cats {
        Some((names, open)) if bar => draw_rb_categories(ui, lay, names, *open, u, out),
        Some(_) => {}
        None if b.idle() => {}
        None => draw_categories(ui, lay, &["FOLDER"], u),
    }
    // A rekordbox track list is one full-width table (PREVIEW, TRACK, BPM, KEY).
    if cats.is_some() && !b.entries().is_empty() && b.entries().iter().all(|e| !e.is_dir) {
        draw_track_table(ui, lay, b, &rows, lx, 628.0, 4, u, out);
        // INFO (the key in the table head): the highlighted track's details
        // over the right of the table.
        if let Some(e) = b.selected_entry().filter(|e| !e.is_dir).filter(|_| b.info_on()) {
            let right = Rect::from_min_max(Pos2::new(sc.min.x + 732.0 * u, sc.min.y + 92.0 * u), Pos2::new(sc.max.x, sc.min.y + 628.0 * u));
            ui.painter().rect_filled(right, 0.0, Color32::from_rgb(50, 50, 50));
            draw_browse_info(ui, b, e, sc, right, u, out);
        }
        if let Some(name) = snap.loading {
            label(ui, Pos2::new(sc.min.x + 1000.0 * u, sc.min.y + 45.0 * u), Align2::RIGHT_CENTER, format!("LOADING  {name}"), 18.0, u, BARS_ORANGE);
        }
        return draw_status_strip(ui, snap, lay, u, out);
    }
    let head = match names {
        Some(f) => f_label(f),
        None if b.on_rb_history() => "HISTORY".to_string(),
        None => match &cats {
            Some((n, Some(o))) => n.get(*o).cloned().unwrap_or_else(|| "PLAYLIST".to_string()),
            Some(_) => "PLAYLIST".to_string(),
            None => "FOLDER".to_string(),
        },
    };
    let left = Rect::from_min_max(Pos2::new(sc.min.x + lx * u, sc.min.y + 92.0 * u), Pos2::new(sc.min.x + 730.0 * u, sc.min.y + 628.0 * u));
    draw_list_lit(ui, left, &head, &rows, b.selected, !b.cat_focus(), "— empty —", u, Some(out));
    let right = Rect::from_min_max(Pos2::new(sc.min.x + 732.0 * u, sc.min.y + 92.0 * u), Pos2::new(sc.max.x, sc.min.y + 628.0 * u));
    ui.painter().rect_filled(right, 0.0, BG);
    ui.painter().line_segment([Pos2::new(right.min.x - 1.0 * u, right.min.y), Pos2::new(right.min.x - 1.0 * u, right.max.y)], Stroke::new(2.0 * u, PANE_HEAD));
    match b.selected_entry() {
        Some(e) if !e.is_dir => draw_browse_info(ui, b, e, sc, right, u, out),
        _ if b.db_peek().is_some() => {
            // A linked player's row: what it opens (a BPM's ranges, a
            // range's tracks, a genre's artists, a playlist's tracks).
            let (head, items) = b.db_peek().unwrap();
            let rows: Vec<Row> = items.iter().map(|(d, n)| Row {
                icon: if *d { RowIcon::List } else { RowIcon::Track }, text: n, value: None, tagged: false, played: false, stems: false,
            }).collect();
            draw_list(ui, right, head, &rows, usize::MAX, "", u, None);
        }
        _ if b.rb_preview().is_some() => {
            // A rekordbox name: an artist's albums, else its tracks.
            let (head, items) = b.rb_preview().unwrap();
            let icon = if head == "ALBUM" { RowIcon::Disc } else { RowIcon::Track };
            let rows: Vec<Row> = items.iter().map(|n| Row { icon, text: n, value: None, tagged: false, played: false, stems: false }).collect();
            draw_list(ui, right, head, &rows, usize::MAX, "", u, None);
        }
        _ => {
            // A folder: what is in it, as the next level would list it.
            let peek = b.preview().unwrap_or_default();
            let rows: Vec<Row> = peek.iter().map(|(d, n)| Row {
                icon: if *d { RowIcon::Folder } else { RowIcon::Track }, text: n, value: None, tagged: false, played: false, stems: false,
            }).collect();
            draw_list(ui, right, "FOLDER", &rows, usize::MAX, "", u, None);
        }
    }
    if let Some(name) = snap.loading {
        label(ui, Pos2::new(sc.min.x + 1000.0 * u, sc.min.y + 45.0 * u), Align2::RIGHT_CENTER, format!("LOADING  {name}"), 18.0, u, BARS_ORANGE);
    }
    draw_status_strip(ui, snap, lay, u, out);
}

/// The INFO pane for a highlighted track (right side of BROWSE): details,
/// cover, comment and LOAD.
fn draw_browse_info(ui: &Ui, b: &Browser, e: &crate::browser::Entry, sc: Rect, right: Rect, u: f32, out: &mut Vec<Event>) {
    // As the unit lays it out: artist, album, time, BPM, key, date added,
    // stars, comment; the cover top right; LOAD below.
    ui.painter().rect_filled(right, 0.0, Color32::from_rgb(50, 50, 50));
    let hb = Rect::from_min_size(right.min, Vec2::new(right.width(), 60.0 * u));
    ui.painter().rect_filled(hb, 0.0, PANE_HEAD);
    label(ui, Pos2::new(hb.min.x + 11.0 * u, hb.center().y), Align2::LEFT_CENTER, "INFO", 21.0, u, LABEL);
    let load_ref = e.load();
    let tags = match load_ref {
        Some(crate::browser::Load::Local { path, .. }) => browse_tags(ui.ctx(), path),
        // A linked player's track: what its library knows.
        Some(l @ crate::browser::Load::Db { .. }) => b.db_tags(l),
        _ => None,
    }.unwrap_or_default();
    let (dur, stars) = load_ref.and_then(|l| b.db_extra(l)).unwrap_or((None, 0));
    let artist = tags.artist.clone().or_else(|| e.artist.clone()).unwrap_or_default();
    let bpm = tags.bpm.or(e.bpm).map(|b| format!("{b:.1}")).unwrap_or_default();
    let at = |x: f32, y: f32| Pos2::new(sc.min.x + x * u, sc.min.y + y * u);
    let rule = |y: f32, x1: f32| ui.painter().line_segment([at(742.0, y), at(x1, y)], Stroke::new(1.0_f32, Color32::from_rgb(70, 70, 70)));
    let time = dur.map(|d| format!("{:02}:{:02}", d / 60, d % 60)).unwrap_or_default();
    let rows: [(&str, String); 7] = [
        ("person", artist),
        ("disc", tags.album.clone().unwrap_or_default()),
        ("clock", time),
        ("BPM", bpm),
        ("b#", tags.key.clone().unwrap_or_default()),
        ("cal", tags.year.clone().unwrap_or_default()),
        ("stars", String::new()),
    ];
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = 176.0 + 46.0 * i as f32;
        match *k {
            "person" => icon(ui, Icon::Person, at(758.0, y), u),
            "disc" => icon(ui, Icon::Disc, at(758.0, y), u),
            "clock" => icon(ui, Icon::Clock, at(758.0, y), u),
            "cal" => icon(ui, Icon::Calendar, at(758.0, y), u),
            "stars" => {}
            t => boxed(ui, t, at(758.0, y), u),
        }
        if *k == "stars" {
            for n in 0..5 {
                let c = at(790.0 + 30.0 * n as f32, y);
                if (n as u8) < stars { ui.painter().circle_filled(c, 8.0 * u, TEXT); }
                else { ui.painter().circle_stroke(c, 8.0 * u, Stroke::new(1.5 * u, TEXT)); }
            }
        } else {
            scroll_text(ui, Rect::from_min_max(at(742.0, y - 22.0), at(1062.0, y + 22.0)), at(780.0, y).x, at(780.0, y).y, v, FontId::proportional(24.0 * u), TEXT, true, u);
        }
        rule(y + 23.0, 1062.0);
    }
    draw_art(ui, ui.ctx(), &tags, "browse", Rect::from_min_max(at(1075.0, 160.0), at(1262.0, 347.0)));
    icon(ui, Icon::Bubble, at(758.0, 513.0), u);
    scroll_text(ui, Rect::from_min_max(at(742.0, 490.0), at(1270.0, 536.0)), at(780.0, 513.0).x, at(780.0, 513.0).y,
                &tags.comment.clone().unwrap_or_default(), FontId::proportional(20.0 * u), TEXT, true, u);
    rule(537.0, 1270.0);
    let load = Rect::from_min_max(at(935.0, 552.0), at(1085.0, 602.0));
    if tap(ui, load, "cdj-browse-load").0 { out.push(Event::Deck(ControlEvent::Load)); }
    ui.painter().rect_filled(load, 0.0, Color32::from_rgb(225, 225, 225));
    label(ui, load.center(), Align2::CENTER_CENTER, "LOAD", 22.0, u, Color32::from_rgb(30, 30, 30));
}

fn f_label(f: crate::browser::RbField) -> String {
    use crate::browser::RbField::*;
    match f { Artist => "ARTIST", Album => "ALBUM", Key => "KEY" }.to_string()
}

/// A rekordbox source's category column (unit: 90×66 tiles on a 67 px
/// pitch from y 94, grey 60, the open one blue). Tapping one opens it.
fn draw_rb_categories(ui: &Ui, lay: &Layout, names: &[String], open: Option<usize>, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    let col = Rect::from_min_max(Pos2::new(sc.min.x, sc.min.y + 92.0 * u), Pos2::new(sc.min.x + 90.0 * u, sc.min.y + 628.0 * u));
    ui.painter().rect_filled(col, 0.0, Color32::BLACK);
    for (i, name) in names.iter().enumerate() {
        let t = Rect::from_min_size(Pos2::new(col.min.x, sc.min.y + (94.0 + 67.0 * i as f32) * u), Vec2::new(88.0 * u, 66.0 * u));
        if t.max.y > col.max.y + 1.0 { break; }
        let lit = open == Some(i);
        ui.painter().rect_filled(t, 0.0, if lit { SEL_BLUE } else { Color32::from_rgb(60, 60, 60) });
        if tap(ui, t, &format!("cdj-rbcat-{i}")).0 { out.push(Event::Ui(UiEvent::BrowseCategory(i))); }
        let c = Pos2::new(t.center().x, t.min.y + 24.0 * u);
        match name.as_str() {
            "ARTIST" => icon(ui, Icon::Person, c, u),
            "ALBUM" => icon(ui, Icon::Disc, c, u),
            "TRACK" => { label(ui, c, Align2::CENTER_CENTER, "♪", 28.0, u, TEXT); }
            "KEY" => boxed(ui, "b#", c, u),
            "PLAYLIST" => icon(ui, Icon::List, c, u),
            "HISTORY" => icon(ui, Icon::Clock, c, u),
            "MATCHING" => icon(ui, Icon::Rings, c, u),
            _ => folder(ui, c, u * 1.3, TEXT),
        }
        label(ui, Pos2::new(t.center().x, t.min.y + 52.0 * u), Align2::CENTER_CENTER, name, 13.0, u, TEXT);
    }
}

/// A stick track's 3-band preview (the CDJ-3000's PWV6, from the `.2EX`
/// beside its `.DAT`), read once and kept in egui memory; the same columns a
/// linked player serves, so the PREVIEW cell draws them the same way.
/// `None` for a stick exported without `.2EX` files (it keeps the blue one).
fn rb_bands(ctx: &egui::Context, anlz: &std::path::Path) -> Option<std::sync::Arc<Vec<[u8; 3]>>> {
    let id = Id::new(("cdj3k-rbbands", anlz));
    if let Some(w) = ctx.data(|d| d.get_temp::<Option<std::sync::Arc<Vec<[u8; 3]>>>>(id)) { return w; }
    let w = opendeck_rekordbox::read_anlz_section(&anlz.with_extension("2EX"), b"PWV6")
        .and_then(|b| crate::dbsession::parse_bands(&b));
    ctx.data_mut(|d| d.insert_temp(id, w.clone()));
    w
}

/// A rekordbox track's blue preview (height 0–31, whiteness 0–7 per column),
/// read from its analysis file once and kept in egui memory.
fn rb_wave(ctx: &egui::Context, anlz: &std::path::Path) -> Option<std::sync::Arc<Vec<(u8, u8)>>> {
    let id = Id::new(("cdj3k-rbwave", anlz));
    if let Some(w) = ctx.data(|d| d.get_temp::<Option<std::sync::Arc<Vec<(u8, u8)>>>>(id)) { return w; }
    let w = opendeck_rekordbox::read_anlz(anlz).ok().map(|a| a.preview).filter(|p| !p.is_empty()).map(std::sync::Arc::new);
    ctx.data_mut(|d| d.insert_temp(id, w.clone()));
    w
}

/// A cover image file (rekordbox artwork) as a texture, decoded once per file.
fn file_art(ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureHandle> {
    let id = Id::new(("cdj3k-fileart", path));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) { return t; }
    let mime = match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        _ => "image/jpeg",
    };
    let tex = std::fs::read(path).ok().and_then(|b| decode_art(mime, &b))
        .map(|img| ctx.load_texture(format!("cdj3k-fileart-{}", path.display()), img, egui::TextureOptions::LINEAR));
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// The PREVIEW cell of a track row: the blue preview bottom-anchored on black
/// (unit: 192×44 at x 92), then the cover in the 47 px square at x 284.
/// The colour mode of the waveforms (the renderer's `ColorMode` as a number:
/// 0 RGB, 1 3-band, 2 blue), for the track table's previews.
/// RGB waveform entries ([red, green, blue] 0-7 and height 0-31, as a
/// player's PWV5) for one pixel, as a CDJ-3000 draws them (fitted on
/// cdj3k-emu, 2026-11-24; `waveform_cpu::rgb_bar` is the same model):
/// `own` = the pixel's entries, `both` = its and the next pixel's. The outer
/// layer is the tallest of `both` in its colour at 109; the core is their
/// mean height in the colour of the tallest of `own`, at 224. Heights as
/// fractions of full: (outer, its colour, core, its colour).
pub(crate) fn pwv5_layers(own: &[[u8; 4]], both: &[[u8; 4]]) -> (f32, Color32, f32, Color32) {
    let tallest = |s: &[[u8; 4]]| s.iter().max_by_key(|e| e[3]).copied().unwrap_or([0; 4]);
    let (outer, core_c) = (tallest(both), tallest(own));
    let c = |e: [u8; 4], top: f32| { let n = crate::waveform_cpu::rgb_norm([e[0] as f32, e[1] as f32, e[2] as f32], top); Color32::from_rgb(n[0] as u8, n[1] as u8, n[2] as u8) };
    let mean_h = both.iter().map(|e| e[3] as f32).sum::<f32>() / both.len().max(1) as f32;
    (outer[3] as f32 / 31.0, c(outer, 109.0), mean_h / 31.0, c(core_c, 224.0))
}

static WAVE_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
pub fn set_wave_mode(m: u8) { WAVE_MODE.store(m, std::sync::atomic::Ordering::Relaxed); }

/// WAVEFORM DIVISIONS → PHRASE: the track's phrases in the strip under the
/// overall waveform, where the time scale is otherwise, as a CDJ-3000 draws
/// rekordbox's phrase data there: a block a phrase in its colour, a dark
/// line between phrases, the label where it fits, and a dashed white line
/// along the bottom where a fill-in ends the phrase.
fn draw_phrases(ui: &Ui, snap: &DeckSnapshot, ru: Rect, total: f32, u: f32) {
    let p = ui.painter();
    let x = |pos: u64| ru.min.x + (pos as f32 / total).clamp(0.0, 1.0) * ru.width();
    let (top, bottom) = (ru.min.y + 1.0 * u, ru.max.y - 1.0 * u);
    for ph in snap.phrases {
        let (a, b) = (x(ph.start), x(ph.end));
        if b - a < 0.5 { continue; }
        let block = Rect::from_min_max(Pos2::new(a, top), Pos2::new(b, bottom));
        p.rect_filled(block, 0.0, Color32::from_rgb(ph.rgb[0], ph.rgb[1], ph.rgb[2]));
        p.line_segment([Pos2::new(a, top), Pos2::new(a, bottom)], Stroke::new(1.0 * u, Color32::BLACK));
        if let Some(f) = ph.fill {
            let (fa, y) = (x(f), bottom - 1.5 * u);
            let mut d = fa;
            while d < b - 1.0 {
                p.line_segment([Pos2::new(d, y), Pos2::new((d + 4.0 * u).min(b - 1.0), y)], Stroke::new(2.0 * u, Color32::WHITE));
                d += 7.0 * u;
            }
        }
    }
    // Labels: one across each run of the same phrase (an 8-bar chorus after
    // another reads "Chorus" once, not "Cho Cho Cho"), clipped to the run,
    // left out where not even a few letters fit.
    let mut i = 0;
    while i < snap.phrases.len() {
        let ph = &snap.phrases[i];
        let mut j = i + 1;
        while j < snap.phrases.len() && snap.phrases[j].label == ph.label && snap.phrases[j].start == snap.phrases[j - 1].end { j += 1; }
        let (a, b) = (x(ph.start), x(snap.phrases[j - 1].end));
        if b - a > 24.0 * u {
            let run = Rect::from_min_max(Pos2::new(a, top), Pos2::new(b, bottom));
            let text = if ph.dark_text { Color32::BLACK } else { Color32::WHITE };
            ui.painter().with_clip_rect(run.shrink(1.0)).text(Pos2::new(a + 3.0 * u, run.center().y), Align2::LEFT_CENTER,
                &ph.label, FontId::proportional(12.0 * u), text);
        }
        i = j;
    }
}

/// A 3-band preview column (PWV6 low, mid, high) as a CDJ-3000 stacks it:
/// the heights of the tops of its low (blue), mid (amber) and high (white)
/// parts above the baseline, in a cell `height` high.  Measured on the
/// unit (cdj3k-emu, fw 3.22, its own BROWSE and overview against the PWV6
/// bytes it serves, 2026-11-17): the mid counts half as much as the low,
/// the high 0.54, and 143 units of that sum fill the cell; fitted to 2.9 px
/// rms on a 46 px row, the same ratios on the 40 px overview.
fn three_band_stack(m: [u8; 3], height: f32) -> [f32; 3] {
    const FULL: f32 = 143.0;
    let lo = m[0] as f32;
    let mid = lo + 0.5 * m[1] as f32;
    let hi = mid + 0.54 * m[2] as f32;
    [lo, mid, hi].map(|v| (height * v / FULL).min(height))
}

/// A waveform column of 3 band levels (low, mid, high) in the colour mode of
/// the main waveform (0 RGB, 1 3-band): its colour and height as a fraction.
fn band_style(mode: u8, m: [u8; 3]) -> Option<(Color32, f32)> {
    let top = *m.iter().max().unwrap_or(&0) as f32;
    if top <= 0.0 { return None; }
    let col = if mode == 0 {
        // RGB: bass red, mid green, high blue, scaled to full brightness.
        let k = 255.0 / top;
        Color32::from_rgb((m[0] as f32 * k) as u8, (m[1] as f32 * k) as u8, (m[2] as f32 * k) as u8)
    } else {
        // 3-band: the loudest band's colour (blue low, amber mid, white high).
        match m.iter().position(|&v| v as f32 == top) {
            Some(0) => Color32::from_rgb(58, 123, 240),
            Some(1) => Color32::from_rgb(240, 160, 48),
            _ => Color32::from_rgb(235, 235, 235),
        }
    };
    Some((col, (top / 127.0).min(1.0)))
}

fn draw_row_preview(ui: &Ui, b: &Browser, e: &crate::browser::Entry, x0: f32, y0: f32, u: f32, wave_on: bool) {
    let p = ui.painter();
    // The whole PREVIEW cell but the cover: the wave runs edge to edge.
    let wave = Rect::from_min_max(Pos2::new(x0 + 1.0 * u, y0 + 2.0 * u), Pos2::new(x0 + 191.0 * u, y0 + 46.0 * u));
    if wave_on { p.rect_filled(wave, 0.0, Color32::BLACK); }
    let anlz = match e.load() { Some(crate::browser::Load::Local { analyze: Some(a), .. }) => Some(a.clone()), _ => None };
    let mode = WAVE_MODE.load(std::sync::atomic::Ordering::Relaxed);
    let bands = if mode == 2 || !wave_on { None } else {
        e.load().and_then(|l| b.db_bands(l)).or_else(|| anlz.as_ref().and_then(|a| rb_bands(ui.ctx(), a)))
    };
    let cols = (wave.width() / u).floor().max(1.0) as usize;   // one stroke per unit pixel
    let step = wave.width() / cols as f32;
    if let Some(w) = bands {
        let n = w.len().max(1);
        // Filled bars that meet edge to edge (a column-wide anti-aliased line
        // bleeds into its neighbours).
        let bar = |c: usize, h: f32, col: Color32| if h > 0.0 {
            let (xa, xb) = (wave.min.x + c as f32 * step, wave.min.x + (c + 1) as f32 * step);
            p.rect_filled(Rect::from_min_max(Pos2::new(xa, wave.max.y - h.min(wave.height())), Pos2::new(xb, wave.max.y)), 0.0, col);
        };
        if mode == 1 {
            // 3BAND as a CDJ-3000 draws it: the bands stacked, low at the
            // bottom, the mid on it, the high on top.  Each band is its own
            // segment (blue 0→low, amber low→mid, white mid→high), one column a
            // physical pixel: painted as overlapping bars, a sub-pixel column's
            // anti-aliased edge let the layers under it show through, and the
            // whole preview came out purple-grey.
            // Edges on physical pixel boundaries: off them, every pixel is half
            // covered by two anti-aliased bars and the preview comes out dim
            // (measured 0.6 of the colours).
            let ppp = ui.ctx().pixels_per_point();
            let snap = |v: f32| (v * ppp).round() / ppp;
            let (left, base) = (snap(wave.min.x), snap(wave.max.y));
            let px = ((snap(wave.max.x) - left) * ppp).round().max(1.0) as usize;
            let (blue, amber) = (Color32::from_rgb(0, 85, 225), Color32::from_rgb(255, 166, 0));
            for c in 0..px {
                let (a, z) = (c * n / px, ((c + 1) * n / px).max(c * n / px + 1).min(n));
                let m = w[a..z].iter().fold([0u8; 3], |m, v| [m[0].max(v[0]), m[1].max(v[1]), m[2].max(v[2])]);
                let [lo, mid, hi] = three_band_stack(m, wave.height()).map(snap);
                let xa = left + c as f32 / ppp;
                for (y0, y1, colour) in [(0.0, lo, blue), (lo, mid, amber), (mid, hi, Color32::WHITE)] {
                    if y1 > y0 {
                        p.rect_filled(Rect::from_min_max(Pos2::new(xa, base - y1), Pos2::new(xa + 1.0 / ppp, base - y0)), 0.0, colour);
                    }
                }
            }
        } else {
        for c in 0..cols {
            // RGB as a CDJ-3000 draws it: each entry's RGB levels (from the
            // 3-band preview by percentile, `rgb_levels_from_preview`); the
            // tallest entry under the pixel is the outer layer, the mean the
            // core (`pwv5_layers`), standing on the baseline.
            let (a, z) = (c * n / cols, ((c + 1) * n / cols).max(c * n / cols + 1).min(n));
            let z2 = (z + (z - a)).min(n);
            let span: Vec<[u8; 4]> = w[a..z2].iter().map(|v| {
                let lv = opendeck_mediaserver::rgb_levels_from_preview(v[0] as f32, v[1] as f32, v[2] as f32);
                let top = *v.iter().max().unwrap_or(&0) as f32;
                [lv[0].round() as u8, lv[1].round() as u8, lv[2].round() as u8, (top / 127.0 * 31.0).round().min(31.0) as u8]
            }).collect();
            let (outer, outer_c, core, core_c) = pwv5_layers(&span[..z - a], &span);
            bar(c, wave.height() * outer, outer_c);
            bar(c, wave.height() * core, core_c);
        }
        }
    } else if let Some(w) = anlz.as_deref().filter(|_| wave_on).and_then(|a| rb_wave(ui.ctx(), a)).or_else(|| e.load().filter(|_| wave_on).and_then(|l| b.db_wave(l))) {
        let n = w.len().max(1);
        for c in 0..cols {
            // The loudest source column under each pixel column.
            let (a, z) = (c * n / cols, ((c + 1) * n / cols).max(c * n / cols + 1).min(n));
            let (h, wh) = w[a..z].iter().fold((0u8, 0u8), |m, &(h, wh)| if h > m.0 { (h, wh) } else { m });
            if h == 0 { continue; }
            let top = wave.max.y - wave.height() * h as f32 / 31.0;
            let x = wave.min.x + (c as f32 + 0.5) * step;
            // Unit colours: blue (18,96,151) brightening with whiteness.
            let k = wh as f32 / 7.0;
            let col = Color32::from_rgb((18.0 + 90.0 * k) as u8, (96.0 + 90.0 * k) as u8, (151.0 + 80.0 * k) as u8);
            p.line_segment([Pos2::new(x, top), Pos2::new(x, wave.max.y)], Stroke::new(step.max(1.0), col));
        }
    }
    let art = Rect::from_min_size(Pos2::new(x0 + if wave_on { 192.0 } else { 0.0 } * u, y0 + 0.5 * u), Vec2::splat(47.0 * u));
    if let Some(tags) = e.load().and_then(|l| b.db_tags(l)).filter(|t| t.artwork.is_some()) {
        draw_art(ui, ui.ctx(), &tags, &format!("row-{}", e.name), art);
    } else {
        match e.art.as_deref().and_then(|a| file_art(ui.ctx(), a)) {
            Some(tex) => { p.image(tex.id(), art, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE); }
            None => { p.rect_filled(art, 0.0, Color32::from_rgb(30, 30, 30)); }
        }
    }
}

/// A rekordbox track list as the unit draws it: PREVIEW (blue preview +
/// cover), TRACK ▲ [count], BPM, KEY; the highlighted row carries
/// LOAD in the BPM/KEY cells. Tap selects, a second tap (or LOAD) loads.
fn draw_track_table(ui: &Ui, lay: &Layout, b: &Browser, rows: &[Row], left: f32, bottom: f32, count_digits: usize, u: f32, out: &mut Vec<Event>) {
    // Columns from the left edge: PREVIEW 239, then TRACK from +240.
    let pw = if b.previews_on() { 239.0 } else { 48.0 };
    let (pv, tr) = (left + pw, left + pw + 1.0);
    let vis = (((bottom - 152.0) / ROW_H).floor() as usize).max(1);
    let sc = lay.screen;
    let at = |x: f32, y: f32| Pos2::new(sc.min.x + x * u, sc.min.y + y * u);
    let p = ui.painter();
    let grey = Color32::from_rgb(60, 60, 60);
    let hb = Rect::from_min_max(at(left, 92.0), at(1280.0, 152.0));
    p.rect_filled(hb, 0.0, grey);
    for x in [pv, 1079.0, 1189.0] {
        p.line_segment([at(x, 92.0), at(x, 152.0)], Stroke::new(1.5 * u, Color32::BLACK));
    }
    // ▲ drawn: the default font has no triangle glyph.
    let up = |r: Rect, c: Color32| {
        let (x, y, h) = (r.max.x + 12.0 * u, r.center().y, 7.0 * u);
        ui.painter().add(Shape::convex_polygon(vec![Pos2::new(x, y + h), Pos2::new(x + 2.0 * h, y + h), Pos2::new(x + h, y - h)], c, Stroke::NONE));
        x + 2.0 * h
    };
    if b.previews_on() { label(ui, at(left + 11.0, 122.0), Align2::LEFT_CENTER, "PREVIEW", 21.0, u, LABEL); }
    let th = label(ui, at(tr + 11.0, 122.0), Align2::LEFT_CENTER, "TRACK", 21.0, u, ZOOM_BLUE);
    let tx = up(th, ZOOM_BLUE);
    label(ui, Pos2::new(tx + 22.0 * u, th.center().y), Align2::LEFT_CENTER, format!("[{:0w$}]", rows.len(), w = count_digits), 21.0, u, LABEL);
    up(label(ui, at(1090.0, 122.0), Align2::LEFT_CENTER, "BPM", 21.0, u, LABEL), LABEL);
    up(label(ui, at(1200.0, 122.0), Align2::LEFT_CENTER, "KEY", 21.0, u, LABEL), LABEL);
    // The tab strip above the table: PREVIEW, text size (inert), INFO.
    {
        let pt = Rect::from_min_max(at(890.0, 8.0), at(1045.0, 84.0));
        let on = b.previews_on();
        p.rect_filled(pt, 0.0, if on { SEL_BLUE } else { Color32::from_rgb(50, 50, 50) });
        label(ui, pt.center(), Align2::CENTER_CENTER, "PREVIEW", 19.0, u, TEXT);
        if tap(ui, pt, "cdj-trk-preview").0 { out.push(Event::Ui(UiEvent::BrowsePreview)); }
        let at_ = Rect::from_min_max(at(1050.0, 8.0), at(1165.0, 84.0));
        p.rect_filled(at_, 0.0, Color32::from_rgb(45, 45, 45));
        // A A A: three sizes, the current one bright and underlined.
        for (n, sz) in [14.0f32, 20.0, 27.0].into_iter().enumerate() {
            let pos = Pos2::new(at_.min.x + (22.0 + 36.0 * n as f32) * u, at_.center().y + 4.0 * u);
            let cur = n as u8 == b.font_size();
            let r = label(ui, pos, Align2::CENTER_CENTER, "A", sz, u, if cur { TEXT } else { LABEL });
            if cur { ui.painter().line_segment([Pos2::new(r.min.x, r.max.y + 3.0 * u), Pos2::new(r.max.x, r.max.y + 3.0 * u)], Stroke::new(2.0 * u, TEXT)); }
        }
        if tap(ui, at_, "cdj-trk-font").0 { out.push(Event::Ui(UiEvent::BrowseFont)); }
        // No INFO pane in SEARCH (the keyboard takes the room).
        let it = Rect::from_min_max(at(1172.0, 8.0), at(1275.0, 84.0));
        if bottom >= 628.0 {
        let ion = b.info_on();
        p.rect_filled(Rect::from_center_size(Pos2::new(it.min.x + 14.0 * u, it.center().y), Vec2::splat(24.0 * u)), 2.0, if ion { SEL_BLUE } else { Color32::from_rgb(70, 70, 70) });
        label(ui, Pos2::new(it.min.x + 66.0 * u, it.center().y), Align2::CENTER_CENTER, "INFO", 19.0, u, if ion { SEL_BLUE } else { TEXT });
        if tap(ui, it, "cdj-trk-info").0 { out.push(Event::Ui(UiEvent::BrowseInfo)); }
        }
    }
    // The second-row key: a box with ⌃⌄, lit while a detail row shows.
    let sb = Rect::from_min_max(at(1011.0, 98.0), at(1069.0, 146.0));
    p.rect_filled(sb, 0.0, if b.detail_name().is_some() { SEL_BLUE } else { Color32::from_rgb(50, 50, 50) });
    if tap(ui, sb, "cdj-trk-detail").0 { out.push(Event::Ui(UiEvent::BrowseDetail)); }
    // The second column beside TRACK (ARTIST or ALBUM), when switched on.
    let dx = b.detail_name().map(|_| tr + (1079.0 - tr) * 0.5);
    if let (Some(n), Some(dx)) = (b.detail_name(), dx) {
        p.line_segment([at(dx, 92.0), at(dx, 152.0)], Stroke::new(1.5 * u, Color32::BLACK));
        label(ui, at(dx + 11.0, 122.0), Align2::LEFT_CENTER, n, 21.0, u, LABEL);
    }
    outline(ui, sb, Color32::BLACK, u);
    let (cx, cy) = (sb.center().x, sb.center().y);
    let st = Stroke::new(1.5 * u, LABEL);
    p.line_segment([Pos2::new(cx - 6.0 * u, cy - 4.0 * u), Pos2::new(cx, cy - 10.0 * u)], st);
    p.line_segment([Pos2::new(cx, cy - 10.0 * u), Pos2::new(cx + 6.0 * u, cy - 4.0 * u)], st);
    p.line_segment([Pos2::new(cx - 6.0 * u, cy + 4.0 * u), Pos2::new(cx, cy + 10.0 * u)], st);
    p.line_segment([Pos2::new(cx, cy + 10.0 * u), Pos2::new(cx + 6.0 * u, cy + 4.0 * u)], st);
    let fsz = [22.0, 27.0, 32.0][b.font_size() as usize];
    let sel = b.selected;
    let first = sel.saturating_sub(vis / 2).min(rows.len().saturating_sub(vis));
    for k in 0..vis {
        let y = 152.0 + ROW_H * k as f32;
        if y + ROW_H > bottom + 1.0 { break; }
        let i = first + k;
        let row = Rect::from_min_max(at(left, y), at(1280.0, y + ROW_H));
        // Column rules, as the unit draws them (not through the LOAD key).
        let rules = |skip_value_cols: bool| for x in [pv, 1079.0, 1189.0] {
            if skip_value_cols && x > pv { continue; }
            ui.painter().line_segment([at(x, y), at(x, y + ROW_H)], Stroke::new(1.0 * u, Color32::from_rgb(70, 70, 70)));
        };
        let (Some(r), Some(e)) = (rows.get(i), b.entries().get(i)) else {
            p.rect_filled(row, 0.0, if k % 2 == 0 { ROW_GREY } else { BG });
            rules(false);
            continue;
        };
        let lit = i == sel && !b.cat_focus();
        let stripe = if k % 2 == 0 { Color32::from_rgb(40, 40, 40) } else { BG };
        p.rect_filled(Rect::from_min_max(at(left, y), at(pv, y + ROW_H)), 0.0, stripe);
        draw_row_preview(ui, b, e, sc.min.x + left * u, sc.min.y + y * u, u, b.previews_on());
        p.rect_filled(Rect::from_min_max(at(tr, y), at(1280.0, y + ROW_H)), 0.0, if lit { SEL_BLUE } else { stripe });
        let cy = sc.min.y + (y + ROW_H / 2.0) * u;
        let title = Rect::from_min_max(at(tr, y), at(1079.0, y + ROW_H));
        if tap(ui, title, &format!("cdj-trk-{i}")).0 {
            out.push(if b.cat_focus() { Event::Ui(UiEvent::BrowseRow(i)) }
                     else { Event::Deck(if lit { ControlEvent::Load } else { ControlEvent::BrowseEncoderDelta { delta: i as i32 - sel as i32 } }) });
        }
        track_icon(ui, Pos2::new(sc.min.x + (tr + 23.0) * u, cy), r.stems, u);
        let tcol = if r.played { PLAYED } else { TEXT };
        let title_end = dx.map_or(1075.0, |d| d - 4.0);
        scroll_text(ui, Rect::from_min_max(at(tr, y), at(title_end, y + ROW_H)), sc.min.x + (tr + 46.0) * u, cy,
                    r.text, FontId::proportional(fsz * u), tcol, lit, u);
        if let Some(d) = dx {
            p.line_segment([at(d, y), at(d, y + ROW_H)], Stroke::new(1.0 * u, Color32::from_rgb(70, 70, 70)));
            scroll_text(ui, Rect::from_min_max(at(d + 2.0, y), at(1075.0, y + ROW_H)), sc.min.x + (d + 10.0) * u, cy,
                        &b.detail_text(e), FontId::proportional(fsz * 0.9 * u), LABEL, lit, u);
        }
        if r.tagged { p.circle_filled(Pos2::new(sc.min.x + 1068.0 * u, cy), 5.0 * u, BARS_ORANGE); }
        rules(lit);
        if lit {
            let load = Rect::from_min_max(at(1080.0, y), at(1280.0, y + ROW_H));
            p.rect_filled(load, 0.0, Color32::from_rgb(225, 225, 225));
            label(ui, load.center(), Align2::CENTER_CENTER, "LOAD", 22.0, u, Color32::BLACK);
            if tap(ui, load, &format!("cdj-trk-load-{i}")).0 { out.push(Event::Deck(ControlEvent::Load)); }
        } else {
            let (mb, mk) = e.load().map(|l| b.db_bpm_key(l)).unwrap_or((None, None));
            if let Some(bpm) = e.bpm.or(mb).filter(|b| *b > 0.0) {
                label(ui, Pos2::new(sc.min.x + 1178.0 * u, cy), Align2::RIGHT_CENTER, format!("{bpm:.1}"), fsz, u, TEXT);
            }
            if let Some(k) = e.key.clone().or(mk) {
                label(ui, Pos2::new(sc.min.x + 1200.0 * u, cy), Align2::LEFT_CENTER, k, fsz, u, TEXT);
            }
        }
    }
    // Scroll position.
    if rows.len() > vis {
        let track = Rect::from_min_max(at(1275.0, 152.0), at(1280.0, bottom));
        let h = track.height() * vis as f32 / rows.len() as f32;
        let y0 = track.min.y + (track.height() - h) * first as f32 / (rows.len() - vis) as f32;
        p.rect_filled(Rect::from_min_size(Pos2::new(track.min.x, y0), Vec2::new(track.width(), h)), 0.0, DIM);
    }
}

/// SEARCH (measured on the unit): the text field in the header, the results
/// as the track table (six rows, no category column) and the keyboard below,
/// with a 123 page for digits and symbols.
fn draw_search(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, b: &Browser, tags: &TagList, u: f32, out: &mut Vec<Event>) {
    let stems_on = snap.stems.state != StemsState::Off;   // OverCue's "S" mark only with MENU → STEMS on
    use crate::input::SearchEdit as S;
    let sc = lay.screen;
    let at = |x: f32, y: f32| Pos2::new(sc.min.x + x * u, sc.min.y + y * u);
    let p = ui.painter();
    // Header: source tile, then the search field.
    p.rect_filled(lay.header, 0.0, HEADER);
    let st = lay.source;
    draw_source_tile(ui, snap, st, Tile { kind: b.source_kind(), badge: b.source_badge() }, u);
    let field = Rect::from_min_max(at(109.0, 20.0), at(874.0, 70.0));
    p.rect_filled(field, 0.0, Color32::BLACK);
    let m = at(137.0, 43.0);
    p.circle_stroke(m, 7.0 * u, Stroke::new(2.0 * u, LABEL));
    p.line_segment([Pos2::new(m.x + 5.0 * u, m.y + 5.0 * u), Pos2::new(m.x + 11.0 * u, m.y + 11.0 * u)], Stroke::new(2.5 * u, LABEL));
    let q = b.search_query();
    let t = ui.painter().with_clip_rect(field).text(at(173.0, 45.0), Align2::LEFT_CENTER, q, FontId::proportional(28.0 * u), TEXT);
    let cx = if q.is_empty() { at(176.0, 0.0).x } else { t.max.x + 3.0 * u };
    p.line_segment([Pos2::new(cx, sc.min.y + 31.0 * u), Pos2::new(cx, sc.min.y + 59.0 * u)], Stroke::new(2.0 * u, TEXT));

    // Results.
    let rows: Vec<Row> = b.entries().iter().map(|e| Row {
        icon: RowIcon::Track, text: &e.name, value: None,
        tagged: e.load().map_or(false, |l| tags.contains(l)),
        played: e.load().map_or(false, |l| b.was_played(l)),
        stems: stems_on && e.load().is_some_and(|l| b.has_stems(l)),
    }).collect();
    draw_track_table(ui, lay, b, &rows, 0.0, 439.0, 3, u, out);

    // Keyboard.
    let kb = Rect::from_min_max(at(0.0, 439.0), at(1280.0, 720.0));
    p.rect_filled(kb, 0.0, Color32::from_rgb(35, 35, 35));
    p.line_segment([at(0.0, 439.0), at(1280.0, 439.0)], Stroke::new(1.5 * u, Color32::from_rgb(75, 75, 75)));
    let page_id = Id::new("cdj3k-search-123");
    let digits = ui.ctx().data(|d| d.get_temp::<bool>(page_id)).unwrap_or(false);
    let rows_k: [(&str, f32); 3] = if digits {
        [("1234567890", 145.0), ("#+-/:()&@", 195.0), (".,?!'\"~", 295.0)]
    } else {
        [("QWERTYUIOP", 145.0), ("ASDFGHJKL", 195.0), ("ZXCVBNM", 295.0)]
    };
    let key = |r: Rect, text: &str, id: &str| -> bool {
        let p = ui.painter();
        p.rect_filled(r, 0.0, Color32::from_rgb(48, 48, 48));
        p.line_segment([Pos2::new(r.min.x, r.max.y), Pos2::new(r.max.x, r.max.y)], Stroke::new(2.0 * u, Color32::from_rgb(17, 17, 17)));
        p.line_segment([Pos2::new(r.max.x, r.min.y), Pos2::new(r.max.x, r.max.y)], Stroke::new(2.0 * u, Color32::from_rgb(17, 17, 17)));
        label(ui, r.center(), Align2::CENTER_CENTER, text, 26.0, u, TEXT);
        tap(ui, r, id).0
    };
    for (row, (chars, x0)) in rows_k.iter().enumerate() {
        let y = 459.0 + 84.0 * row as f32;
        for (i, ch) in chars.chars().enumerate() {
            let x = x0 + 100.0 * i as f32;
            if key(Rect::from_min_max(at(x, y), at(x + 90.0, y + 74.0)), &ch.to_string(), &format!("cdj-kb-{row}-{i}")) {
                out.push(Event::Ui(UiEvent::Search(S::Char(ch))));
            }
        }
    }
    // ⌫: a key with a pointed left end.
    let bk = Rect::from_min_max(at(1169.0, 459.0), at(1260.0, 533.0));
    let pts = vec![Pos2::new(bk.min.x, bk.center().y), Pos2::new(bk.min.x + 16.0 * u, bk.min.y), Pos2::new(bk.max.x, bk.min.y),
                   Pos2::new(bk.max.x, bk.max.y), Pos2::new(bk.min.x + 16.0 * u, bk.max.y)];
    p.add(Shape::convex_polygon(pts, Color32::from_rgb(48, 48, 48), Stroke::NONE));
    let (c, a) = (Pos2::new(bk.center().x + 6.0 * u, bk.center().y), 8.0 * u);
    p.line_segment([Pos2::new(c.x - a, c.y - a), Pos2::new(c.x + a, c.y + a)], Stroke::new(2.5 * u, TEXT));
    p.line_segment([Pos2::new(c.x - a, c.y + a), Pos2::new(c.x + a, c.y - a)], Stroke::new(2.5 * u, TEXT));
    if tap(ui, bk, "cdj-kb-back").0 { out.push(Event::Ui(UiEvent::Search(S::Backspace))); }
    if key(Rect::from_min_max(at(1139.0, 543.0), at(1260.0, 617.0)), "CLEAR", "cdj-kb-clear") { out.push(Event::Ui(UiEvent::Search(S::Clear))); }
    if key(Rect::from_min_max(at(1139.0, 627.0), at(1260.0, 701.0)), "SPACE", "cdj-kb-space") { out.push(Event::Ui(UiEvent::Search(S::Char(' ')))); }
    if key(Rect::from_min_max(at(20.0, 627.0), at(140.0, 701.0)), if digits { "ABC" } else { "123" }, "cdj-kb-page") {
        ui.ctx().data_mut(|d| d.insert_temp(page_id, !digits));
    }
}

/// TAG LIST: the tagged tracks; LOAD plays one, TAG TRACK removes it.
fn draw_tag_list(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, tags: &TagList, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    let rows: Vec<Row> = tags.entries().iter().map(|e| Row {
        icon: RowIcon::Track, text: &e.name, value: e.artist.clone(), tagged: false, played: false, stems: false,
    }).collect();
    draw_list_header(ui, snap, lay, &format!("TAG LIST   {} / {}", tags.len(), TagList::MAX), false, cached_tile(), u, out);
    let pane = Rect::from_min_max(Pos2::new(sc.min.x + 92.0 * u, sc.min.y + 92.0 * u), Pos2::new(sc.max.x, sc.min.y + 628.0 * u));
    ui.painter().rect_filled(Rect::from_min_max(Pos2::new(sc.min.x, pane.min.y), Pos2::new(pane.min.x, pane.max.y)), 0.0, COLUMN);
    draw_list(ui, pane, "TRACK", &rows, tags.selected, "No tagged tracks. Tag one in BROWSE.", u, Some(out));
    draw_status_strip(ui, snap, lay, u, out);
}

/// UTILITY: the deck's settings, one per row with its value at the right. The
/// rotary moves the highlight; its press (or a tap on the row) steps the value.
fn draw_utility(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, settings: &Settings, cursor: usize, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    let menu = crate::settings::menu();
    let rows: Vec<Row> = menu.iter().map(|(s, name)| Row {
        icon: RowIcon::None, text: name, tagged: false, played: false, stems: false,
        value: Some(crate::screen::menu_value(settings, snap, *s)),
    }).collect();
    draw_list_header(ui, snap, lay, "UTILITY", false, cached_tile(), u, out);
    let pane = Rect::from_min_max(Pos2::new(sc.min.x + 92.0 * u, sc.min.y + 92.0 * u), Pos2::new(sc.max.x, sc.min.y + 628.0 * u));
    ui.painter().rect_filled(Rect::from_min_max(Pos2::new(sc.min.x, pane.min.y), Pos2::new(pane.min.x, pane.max.y)), 0.0, COLUMN);
    // The knob keeps the highlight mid-list.  A tap highlights a row too,
    // but the list stays put until the knob next moves: scrolling it would
    // put another setting under the pointer, for a second tap to change.
    let held = Id::new("cdj-util-held");   // (the row tapped, the list's first row then)
    let shown = list_shown(pane, u);
    let first = match ui.data(|d| d.get_temp::<(usize, usize)>(held)) {
        Some((row, first)) if row == cursor && (first..first + shown).contains(&cursor) => first,
        _ => list_first(pane, u, cursor, rows.len()),
    };
    draw_list_from(ui, pane, "SETTINGS", &rows, cursor, true, first, "", u, None);
    // A tap on a row steps that setting, as on the XDJ's MENU.
    for (k, i) in (first..rows.len()).take(shown).enumerate() {
        let Some(rr) = list_row(pane, u, k) else { break };
        if tap(ui, rr, &format!("cdj-util-{i}")).0 {
            ui.data_mut(|d| d.insert_temp(held, (i, first)));
            out.push(Event::Ui(UiEvent::MenuTap(i)));
        }
    }
    draw_status_strip(ui, snap, lay, u, out);
}

/// MENU → STEM SERVER: where stems are split over the network, whether it
/// answers, what it runs, and how the last split went.  BACK returns to
/// the list.
fn draw_stem_server(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    draw_list_header(ui, snap, lay, "STEM SERVER", false, cached_tile(), u, out);
    let pane = Rect::from_min_max(Pos2::new(sc.min.x + 92.0 * u, sc.min.y + 92.0 * u), Pos2::new(sc.max.x, sc.min.y + 628.0 * u));
    let p = ui.painter();
    p.rect_filled(Rect::from_min_max(Pos2::new(sc.min.x, pane.min.y), Pos2::new(pane.min.x, pane.max.y)), 0.0, COLUMN);
    p.rect_filled(pane, 0.0, Color32::BLACK);
    let x = pane.min.x + 40.0 * u;
    let lines = snap.stem_server.lines(opendeck_types::time::Instant::now());
    let gap = 48.0_f32.min((pane.height() / u - 60.0) / lines.len().max(1) as f32);
    for (i, (cap, val)) in lines.iter().enumerate() {
        let y = pane.min.y + (36.0 + gap * i as f32) * u;
        label(ui, Pos2::new(x, y), Align2::LEFT_TOP, *cap, 18.0, u, Color32::from_rgb(170, 170, 170));
        label(ui, Pos2::new(x + 170.0 * u, y - 3.0 * u), Align2::LEFT_TOP, val, 24.0, u, if i == 0 { ZOOM_BLUE } else { TEXT });
    }
    draw_status_strip(ui, snap, lay, u, out);
}

/// MENU → ABOUT (the last UTILITY row): the version to quote, where to
/// write, and this deck's addresses on the network.  BACK returns to the
/// list.
fn draw_about(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let sc = lay.screen;
    draw_list_header(ui, snap, lay, "ABOUT", false, cached_tile(), u, out);
    let pane = Rect::from_min_max(Pos2::new(sc.min.x + 92.0 * u, sc.min.y + 92.0 * u), Pos2::new(sc.max.x, sc.min.y + 628.0 * u));
    let p = ui.painter();
    p.rect_filled(Rect::from_min_max(Pos2::new(sc.min.x, pane.min.y), Pos2::new(pane.min.x, pane.max.y)), 0.0, COLUMN);
    p.rect_filled(pane, 0.0, Color32::BLACK);
    let x = pane.min.x + 40.0 * u;
    let mut y = pane.min.y + 50.0 * u;
    let mut line = |t: &str, size: f32, c: Color32, gap: f32| {
        label(ui, Pos2::new(x, y), Align2::LEFT_TOP, t, size, u, c);
        y += gap * u;
    };
    line(&format!("OpenDeck DJ  {}", crate::screen::APP_VERSION), 40.0, TEXT, 80.0);
    line(crate::screen::SUPPORT_LINE, 24.0, ZOOM_BLUE, 70.0);
    line("ON THE NETWORK", 18.0, Color32::from_rgb(170, 170, 170), 36.0);
    if snap.ip_line.is_empty() { line("no network", 24.0, TEXT, 36.0); }
    for a in snap.ip_line.split("  ·  ") { line(a.trim_start_matches("IP "), 24.0, TEXT, 36.0); }
    draw_status_strip(ui, snap, lay, u, out);
}

fn draw_info_block(ui: &Ui, snap: &DeckSnapshot, lay: &Layout, u: f32, out: &mut Vec<Event>) {
    let p = ui.painter();
    // Hairline between the waveform field and the info block.
    let y = lay.screen.min.y + 476.0 * u;
    p.line_segment([Pos2::new(lay.screen.min.x, y), Pos2::new(lay.screen.max.x, y)], Stroke::new(2.0 * u, HEADER));

    // PLAYER
    let r = lay.player;
    outline(ui, r, BOX, u);
    label(ui, Pos2::new(r.center().x, r.min.y + 14.0 * u), Align2::CENTER_CENTER, "PLAYER", 13.0, u, TEXT);
    label(ui, Pos2::new(r.center().x, r.min.y + 54.0 * u), Align2::CENTER_CENTER, snap.player, 52.0, u, TEXT);

    // TRACK (no track numbers yet: the loaded track is 01)
    let r = lay.track;
    label(ui, Pos2::new(r.center().x, r.min.y + 17.0 * u), Align2::CENTER_CENTER, "TRACK", 16.0, u, TEXT);
    label(ui, Pos2::new(r.center().x, r.min.y + 57.0 * u), Align2::CENTER_CENTER, "01", 56.0, u, TEXT);

    // A.HOT CUE (hot cues load with the track: always on here) and AUTO CUE.
    let r = lay.a_hot_cue;
    outline(ui, r, RED, u);
    label(ui, r.center(), Align2::CENTER_CENTER, "A.HOT CUE", 17.0, u, RED);
    if snap.auto_cue {
        let r = lay.auto_cue;
        outline(ui, r, TEXT, u);
        label(ui, r.center(), Align2::CENTER_CENTER, "AUTO CUE", 17.0, u, TEXT);
    }

    // QUANTIZE (shown only while on, as MT is) and the BEAT JUMP distance.
    if snap.quantize {
        let r = lay.quantize;
        outline(ui, r, RED, u);
        label(ui, Pos2::new(r.center().x, r.min.y + 14.0 * u), Align2::CENTER_CENTER, "QUANTIZE", 13.0, u, RED);
        label(ui, Pos2::new(r.center().x, r.min.y + 36.0 * u), Align2::CENTER_CENTER,
              crate::settings::beats_text(snap.quantize_beats), 24.0, u, RED);
    }
    let r = lay.beat_jump;
    outline(ui, r, TEXT, u);
    label(ui, Pos2::new(r.center().x, r.min.y + 14.0 * u), Align2::CENTER_CENTER, "BEAT JUMP", 13.0, u, TEXT);
    label(ui, Pos2::new(r.center().x, r.min.y + 36.0 * u), Align2::CENTER_CENTER,
          crate::settings::beats_text(snap.beat_jump_beats), 26.0, u, TEXT);

    // Time: REMAIN (elapsed time has no caption), SINGLE, mm:ss + .msec
    let r = lay.time;
    if snap.remain_mode {
        label(ui, Pos2::new(r.min.x + 11.0 * u, r.min.y + 8.0 * u), Align2::LEFT_CENTER, "REMAIN", 15.0, u, TEXT);
    }
    label(ui, Pos2::new(r.min.x + 266.0 * u, r.min.y + 9.0 * u), Align2::CENTER_CENTER, "SINGLE", 15.0, u, TEXT);
    let secs = if snap.remain_mode { snap.remaining_secs() } else { snap.elapsed_secs() };
    let (m, s) = ((secs / 60.0).floor() as u64, (secs % 60.0).floor() as u64);
    let ms = ((secs.fract()) * 1000.0).floor() as u64;
    let big = label(ui, Pos2::new(r.min.x + 9.0 * u, r.min.y + 57.0 * u), Align2::LEFT_CENTER, format!("{m:02}:{s:02}"), 84.0, u, TEXT);
    label(ui, Pos2::new(big.max.x + 2.0 * u, r.min.y + 72.0 * u), Align2::LEFT_CENTER, format!(".{ms:03}"), 44.0, u, TEXT);

    // TEMPO: range badge, ±% readout
    let r = lay.tempo;
    label(ui, Pos2::new(r.min.x + 29.0 * u, r.min.y + 11.0 * u), Align2::CENTER_CENTER, "TEMPO", 15.0, u, TEXT);
    let wide = snap.tempo_range >= 0.99;
    let fill = if wide { None } else if snap.tempo_range < 0.08 { Some(RANGE_6) } else if snap.tempo_range < 0.13 { Some(ORANGE) } else { Some(RANGE_16) };
    match fill {
        Some(c) => {
            p.rect_filled(lay.range, 0.0, c);
            label(ui, lay.range.center(), Align2::CENTER_CENTER, Settings::range_label(snap.tempo_range), 22.0, u, Color32::BLACK);
        }
        None => { label(ui, lay.range.center(), Align2::CENTER_CENTER, "WIDE", 22.0, u, RED); }
    }
    // WIDE shows one decimal, the narrow ranges two.
    let pct = snap.tempo_percent();
    let digits = match (wide, pct.abs() < if wide { 0.05 } else { 0.005 }) {
        (true, true) => "0.0".to_string(),
        (true, false) => format!("{:+.1}", pct),
        (false, true) => "0.00".to_string(),
        (false, false) => format!("{:+.2}", pct),
    };
    let pc = label(ui, Pos2::new(r.max.x - 2.0 * u, r.min.y + 80.0 * u), Align2::RIGHT_BOTTOM, "%", 22.0, u, TEXT);
    label(ui, Pos2::new(pc.min.x - 3.0 * u, r.min.y + 85.0 * u), Align2::RIGHT_BOTTOM, digits, 54.0, u, TEXT);

    // BPM (orange box and digits while this deck is the sync master)
    let r = lay.bpm;
    let c = if snap.master { ORANGE } else { BOX };
    outline(ui, r, c, u);
    label(ui, Pos2::new(r.min.x + 9.0 * u, r.min.y + 11.0 * u), Align2::LEFT_CENTER, "BPM", 14.0, u, TEXT);
    if snap.master {
        let badge = Rect::from_min_max(Pos2::new(r.max.x - 58.0 * u, r.min.y), Pos2::new(r.max.x, r.min.y + 17.0 * u));
        p.rect_filled(badge, 0.0, ORANGE);
        label(ui, badge.center(), Align2::CENTER_CENTER, "MASTER", 13.0, u, TEXT);
    } else if snap.sync {
        let badge = Rect::from_min_max(Pos2::new(r.max.x - 50.0 * u, r.min.y), Pos2::new(r.max.x, r.min.y + 17.0 * u));
        p.rect_filled(badge, 0.0, ZOOM_BLUE);
        label(ui, badge.center(), Align2::CENTER_CENTER, "SYNC", 13.0, u, TEXT);
    }
    if let Some(bpm) = snap.bpm() {
        let tenths = (bpm * 10.0).round() as u64;
        let digit_c = if snap.master { ORANGE } else { TEXT };
        let dec = label(ui, Pos2::new(r.max.x - 12.0 * u, r.min.y + 80.0 * u), Align2::RIGHT_BOTTOM, format!(".{}", tenths % 10), 36.0, u, digit_c);
        label(ui, Pos2::new(dec.min.x, r.min.y + 86.0 * u), Align2::RIGHT_BOTTOM, tenths / 10, 66.0, u, digit_c);
    }

    // Overall waveform: needle search, hot-cue flags, the address bar and the
    // REMAIN time scale.
    needle_touch(ui, lay.overview, out);
    let ov = lay.overview;
    let total = snap.total_samples.max(1) as f32;
    for (i, c) in snap.hot_cues.iter().enumerate() {
        let Some(pos) = c else { continue };
        let x = ov.min.x + *pos as f32 / total * ov.width();
        let flag = Rect::from_min_size(Pos2::new(x, lay.flags.min.y), Vec2::new(13.0 * u, lay.flags.height()));
        p.rect_filled(flag, 0.0, snap.hot_color(i, CUE_GREEN));
        label(ui, flag.center(), Align2::CENTER_CENTER, (b'A' + i as u8) as char, 12.0, u, Color32::BLACK);
    }
    // Memory points: red ▼ over the overview.
    for &m in snap.memory_cues {
        let x = ov.min.x + m as f32 / total * ov.width();
        let f = lay.flags;
        p.add(Shape::convex_polygon(vec![Pos2::new(x - 7.0 * u, f.min.y), Pos2::new(x + 7.0 * u, f.min.y), Pos2::new(x, f.max.y)],
                                    RED, Stroke::NONE));
    }
    // While a track splits, the overview shows where its stems are: the
    // parts not split yet are dimmed, and a blue line runs under the parts
    // that are, so a jump can aim at audio the stem keys will work on.
    if let StemsState::Splitting(_) = snap.stems.state {
        let x = |bin: usize| ov.min.x + bin as f32 / SplitMap::BINS as f32 * ov.width();
        p.rect_filled(Rect::from_min_max(Pos2::new(ov.min.x, ov.max.y - 3.0 * u), ov.max), 0.0, FACE_LIT);
        for (a, b) in snap.stems.split.gaps() {
            p.rect_filled(Rect::from_min_max(Pos2::new(x(a), ov.min.y), Pos2::new(x(b), ov.max.y)), 0.0, Color32::from_black_alpha(160));
            p.rect_filled(Rect::from_min_max(Pos2::new(x(a), ov.max.y - 3.0 * u), Pos2::new(x(b), ov.max.y)), 0.0, Color32::from_rgb(25, 25, 25));
        }
    }
    if snap.total_samples > 0 {
        // The address bar: white where the track has played, red ahead.
        p.rect_filled(lay.address, 0.0, RED);
        let a = lay.address;
        let played = (snap.position as f32 / total).clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_max(a.min, Pos2::new(a.min.x + played * a.width(), a.max.y)), 0.0, TEXT);
        // Major ticks every minute with a grey tick at each half minute:
        // counted back from the end (−m:00, the caption after the tick) in
        // REMAIN, from the start (m:00, the caption before it) otherwise.
        let dur = snap.total_secs();
        let ru = lay.ruler;
        let x_at = |t: f64| ru.min.x + (t / dur) as f32 * ru.width();
        let phrases = snap.divisions == crate::settings::Divisions::Phrase && !snap.phrases.is_empty();
        if phrases { draw_phrases(ui, snap, ru, total, u); }
        let mut half = 1u32;
        while !phrases {
            let t = if snap.remain_mode { dur - half as f64 * 30.0 } else { half as f64 * 30.0 };
            if t < 0.0 || t > dur { break; }
            let x = x_at(t);
            if half % 2 == 0 {
                p.line_segment([Pos2::new(x, ru.min.y), Pos2::new(x, ru.max.y - 2.0 * u)], Stroke::new(3.0 * u, TEXT));
                if snap.remain_mode {
                    label(ui, Pos2::new(x + 6.0 * u, ru.center().y), Align2::LEFT_CENTER, format!("-{}:00", half / 2), 14.0, u, LABEL);
                } else {
                    label(ui, Pos2::new(x - 4.0 * u, ru.center().y), Align2::RIGHT_CENTER, format!("{}:00", half / 2), 14.0, u, LABEL);
                }
            } else {
                p.line_segment([Pos2::new(x, ru.min.y + 2.0 * u), Pos2::new(x, ru.max.y - 5.0 * u)], Stroke::new(1.0_f32, DIM));
            }
            half += 1;
        }
        for x in [ru.min.x, ru.max.x].into_iter().filter(|_| !phrases) {
            p.line_segment([Pos2::new(x, ru.min.y), Pos2::new(x, ru.max.y - 2.0 * u)], Stroke::new(3.0 * u, TEXT));
        }
        // The cue point: an orange ▲ under the overview.
        let x = ov.min.x + snap.cue_point as f32 / total * ov.width();
        p.add(Shape::convex_polygon(vec![Pos2::new(x, ru.min.y), Pos2::new(x + 9.0 * u, ru.max.y), Pos2::new(x - 9.0 * u, ru.max.y)],
                                    BARS_ORANGE, Stroke::NONE));
    }

    // MT, KEY
    if snap.key_lock {
        outline(ui, lay.mt, ORANGE, u);
        label(ui, lay.mt.center(), Align2::CENTER_CENTER, "MT", 21.0, u, ORANGE);
    }
    let k = lay.key;
    label(ui, Pos2::new(k.center().x, k.min.y + 15.0 * u), Align2::CENTER_CENTER, "KEY", 15.0, u, TEXT);
    if let Some(key) = snap.shown_key() {
        label(ui, Pos2::new(k.center().x, k.min.y + 50.0 * u), Align2::CENTER_CENTER, key, 34.0, u, TEXT);
    }
}

#[cfg(test)]
mod key_shift_panel_tests {
    use super::*;
    use egui::{Event as E, PointerButton, RawInput};

    fn click(ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, at: Pos2) -> Vec<Event> {
        let frame = |events: Vec<E>| {
            let mut out = Vec::new();
            let u = lay.screen.height() / ASPECT.y;
            let _ = ctx.run(RawInput { events, screen_rect: Some(lay.screen), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    draw_header(ui, ctx, snap, lay, u, &mut out);
                    if panel(ctx) == Panel::KeyShift { draw_key_panel(ui, snap, lay, u, &mut out); }
                });
            });
            out
        };
        let btn = |pressed| E::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![E::PointerMoved(at)]);
        let mut out = frame(vec![btn(true)]);
        out.extend(frame(vec![btn(false)]));
        out.extend(frame(vec![]));
        out
    }

    /// The KEY SHIFT key opens the panel; − and + step a semitone from where
    /// the key is, RESET returns to 0, and the readouts show the moved key in
    /// the track's own notation.
    #[test]
    fn key_shift_panel_steps_and_resets() {
        let tags = opendeck_decode::TrackTags { key: Some("Fm".into()), ..Default::default() };
        let lay = layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)), true);
        let ctx = egui::Context::default();
        let mut snap = DeckSnapshot::test(&tags);
        click(&ctx, &snap, &lay, lay.keys[1].center());
        assert_eq!(panel(&ctx), Panel::KeyShift);
        let k = key_shift_keys(&lay);
        let shift = |out: Vec<Event>| match out.as_slice() {
            [Event::Deck(ControlEvent::KeyShift { semitones })] => Some(*semitones),
            [] => None,
            other => panic!("{other:?}"),
        };
        assert_eq!(shift(click(&ctx, &snap, &lay, k.plus.center())), Some(1));
        assert_eq!(shift(click(&ctx, &snap, &lay, k.minus.center())), Some(-1));
        assert_eq!(shift(click(&ctx, &snap, &lay, k.reset.center())), None, "RESET at 0 does nothing");
        snap.key_shift = 2;
        assert_eq!(snap.shown_key().as_deref(), Some("Gm"), "Fm up two is Gm");
        assert_eq!(shift(click(&ctx, &snap, &lay, k.plus.center())), Some(3));
        assert_eq!(shift(click(&ctx, &snap, &lay, k.reset.center())), Some(0));
        snap.key_shift = 12;
        assert_eq!(shift(click(&ctx, &snap, &lay, k.plus.center())), None, "an octave is the limit");
        let camelot = opendeck_decode::TrackTags { key: Some("4A".into()), ..Default::default() };
        let mut s2 = DeckSnapshot::test(&camelot);
        s2.key_shift = 1;
        assert_eq!(s2.shown_key().as_deref(), Some("11A"), "Camelot stays Camelot: Fm (4A) + 1 = F#m (11A)");
    }
}

#[cfg(test)]
mod utility_tests {
    use super::*;
    use crate::settings::MENU;
    use egui::{Event as E, PointerButton, RawInput};

    /// One frame of MENU with `cursor` highlighted: its events, and each
    /// setting on show with the point its name is drawn at (so the tests
    /// click what is seen, whatever lays it out).
    fn frame(ctx: &egui::Context, lay: &Layout, cursor: usize, events: Vec<E>) -> (Vec<Event>, Vec<(usize, Pos2)>) {
        let tags = opendeck_decode::TrackTags::default();
        let snap = DeckSnapshot::test(&tags);
        let settings = Settings::default();
        let u = lay.screen.height() / ASPECT.y;
        let mut out = Vec::new();
        let full = ctx.run(RawInput { events, screen_rect: Some(lay.screen), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                draw_utility(ui, &snap, lay, &settings, cursor, u, &mut out);
            });
        });
        let list = Rect::from_min_max(lay.screen.min + Vec2::new(92.0, 152.0) * u, lay.screen.min + Vec2::new(500.0, 628.0) * u);
        let shown = full.shapes.iter().filter_map(|c| match &c.shape {
            Shape::Text(t) => {
                let at = t.visual_bounding_rect().center();
                let i = MENU.iter().position(|(_, name)| *name == t.galley.text())?;
                list.contains(at).then_some((i, at))
            }
            _ => None,
        }).collect();
        (out, shown)
    }

    /// Click `at`: the setting tapped, if any.
    fn click(ctx: &egui::Context, lay: &Layout, cursor: usize, at: Pos2) -> Option<usize> {
        let btn = |pressed| E::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut out = Vec::new();
        for ev in [vec![E::PointerMoved(at)], vec![btn(true)], vec![btn(false)], vec![]] {
            out.extend(frame(ctx, lay, cursor, ev).0);
        }
        let taps: Vec<usize> = out.iter().filter_map(|e| match e { Event::Ui(UiEvent::MenuTap(i)) => Some(*i), _ => None }).collect();
        assert!(taps.len() <= 1, "one click, one setting: {taps:?}");
        taps.first().copied()
    }

    fn lays() -> [Layout; 2] {
        // The screen filling a window, and small, as on the whole deck.
        [Vec2::new(1280.0, 720.0), Vec2::new(320.0, 180.0)].map(|s| layout(Rect::from_min_size(Pos2::ZERO, s), true))
    }

    /// A click on a row steps the setting drawn there, however far the
    /// list has scrolled (the hit areas once stayed where an unscrolled
    /// list's were), and below the list nothing hidden is hit.
    #[test]
    fn a_click_hits_the_row_it_is_on_at_every_scroll() {
        for lay in lays() {
            let u = lay.screen.height() / ASPECT.y;
            for cursor in 0..MENU.len() {
                let shown = frame(&egui::Context::default(), &lay, cursor, vec![]).1;
                assert!(shown.len() >= 5, "cursor {cursor}: rows found where they are drawn ({shown:?})");
                for (i, at) in shown {
                    assert_eq!(click(&egui::Context::default(), &lay, cursor, at), Some(i), "cursor {cursor}: a click on {}", MENU[i].1);
                }
                for y in [640.0, 660.0, 690.0] {
                    let at = lay.screen.min + Vec2::new(600.0, y) * u;
                    assert_eq!(click(&egui::Context::default(), &lay, cursor, at), None, "cursor {cursor}: below the list");
                }
            }
        }
    }

    /// The highlighted row is always on show, the last (ABOUT) too.
    #[test]
    fn every_setting_can_be_scrolled_to() {
        for lay in lays() {
            for cursor in 0..MENU.len() {
                let shown = frame(&egui::Context::default(), &lay, cursor, vec![]).1;
                assert!(shown.iter().any(|(i, _)| *i == cursor), "{} highlighted but not drawn", MENU[cursor].1);
            }
        }
    }

    /// Clicking a row highlights it without moving the list, so clicking
    /// again in the same place steps the same setting; the knob still
    /// centres the highlight.
    #[test]
    fn clicking_a_row_again_steps_the_same_setting() {
        for lay in lays() {
            for (i, at) in frame(&egui::Context::default(), &lay, 8, vec![]).1 {
                let ctx = egui::Context::default();
                assert_eq!(click(&ctx, &lay, 8, at), Some(i));
                for n in 2..=3 {
                    assert_eq!(click(&ctx, &lay, i, at), Some(i), "click {n} on {}", MENU[i].1);
                }
                // The knob moves on: as a list never clicked.
                let turned = (i + 1) % MENU.len();
                assert_eq!(frame(&ctx, &lay, turned, vec![]).1, frame(&egui::Context::default(), &lay, turned, vec![]).1, "knob to {}", MENU[turned].1);
            }
        }
    }
}

#[cfg(test)]
mod stems_panel_tests {
    use super::*;
    use crate::snapshot::StemsView;
    use egui::{Event as E, PointerButton, RawInput};

    /// One frame of the header and, when open, the stems panel.
    fn frame(ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, events: Vec<E>) -> Vec<Event> {
        let mut out = Vec::new();
        let u = lay.screen.height() / ASPECT.y;
        let _ = ctx.run(RawInput { events, screen_rect: Some(lay.screen), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                draw_header(ui, ctx, snap, lay, u, &mut out);
                if panel(ctx) == Panel::Stems { draw_stems_panel(ui, ctx, snap, lay, u, &mut out); }
            });
        });
        out
    }

    fn click(ctx: &egui::Context, snap: &DeckSnapshot, lay: &Layout, at: Pos2) -> Vec<Event> {
        let btn = |pressed| E::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(ctx, snap, lay, vec![E::PointerMoved(at)]);
        let mut out = frame(ctx, snap, lay, vec![btn(true)]);
        out.extend(frame(ctx, snap, lay, vec![btn(false)]));
        out.extend(frame(ctx, snap, lay, vec![]));
        out
    }

    #[test]
    fn the_stems_key_shows_only_with_the_setting_on() {
        let tags = opendeck_decode::TrackTags::default();
        let lay = layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)), true);
        let ctx = egui::Context::default();
        let mut snap = DeckSnapshot::test(&tags);
        // Off (the default): the key is not there; a tap on its spot opens nothing.
        click(&ctx, &snap, &lay, lay.stems_key.center());
        assert_eq!(panel(&ctx), Panel::None);
        // On and ready: it opens the panel, and a tap on DRUMS mutes them.
        snap.stems = StemsView::of(StemsState::Ready);
        click(&ctx, &snap, &lay, lay.stems_key.center());
        assert_eq!(panel(&ctx), Panel::Stems);
        let keys = stem_keys(&lay, 3);
        let drums = keys.stems[0].center();
        let out = click(&ctx, &snap, &lay, drums);
        assert!(matches!(out.as_slice(), [Event::Ui(UiEvent::StemGain { stem: 0, gain })] if *gain == 0.0), "{out:?}");
        let out = click(&ctx, &snap, &lay, keys.full.center());
        assert!(matches!(out.as_slice(), [Event::Ui(UiEvent::StemsFullMix)]), "{out:?}");
        // EQ does nothing (no mixer to drive Stems EQ).
        assert!(click(&ctx, &snap, &lay, keys.eq.center()).is_empty());
        // While loading, the stems are inert.
        snap.stems.state = StemsState::Loading;
        assert!(click(&ctx, &snap, &lay, drums).is_empty());
    }

    /// A track half split (its first half): the screen says whether the
    /// playhead hears stems, and a tap in the unsplit half still counts.
    #[test]
    fn a_half_split_track_says_where_the_stems_are() {
        let tags = opendeck_decode::TrackTags::default();
        let lay = layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)), true);
        let ctx = egui::Context::default();
        let mut snap = DeckSnapshot::test(&tags);
        let mut split = SplitMap::EMPTY;
        for i in 0..SplitMap::BINS / 2 { split.set(i) }
        snap.stems = StemsView { state: StemsState::Splitting(50), split, ..Default::default() };
        snap.total_samples = 1_000_000;
        assert_eq!(split.gaps(), vec![(SplitMap::BINS / 2, SplitMap::BINS)]);

        // In the split half: the stems play, the band only counts.
        snap.position = 250_000;
        assert!(snap.stems.split_at(0.25));
        assert_eq!(stems_status(&snap.stems, true).as_deref(), Some("SPLITTING 50%"));

        // In the half not split yet: the same line (the keys' darker blue
        // says the original is playing) ...
        snap.position = 750_000;
        assert!(!snap.stems.split_at(0.75));
        assert_eq!(stems_status(&snap.stems, false).as_deref(), Some("SPLITTING 50%"));
        // ... and a tap on DRUMS still mutes them, for when the stems land.
        click(&ctx, &snap, &lay, lay.stems_key.center());
        assert_eq!(panel(&ctx), Panel::Stems);
        let out = click(&ctx, &snap, &lay, stem_keys(&lay, 3).stems[0].center());
        assert!(matches!(out.as_slice(), [Event::Ui(UiEvent::StemGain { stem: 0, gain })] if *gain == 0.0), "{out:?}");

        // Fully split: no status line at all, and the stems play everywhere.
        snap.stems = StemsView::of(StemsState::Ready);
        assert!(snap.stems.split_at(0.75) && stems_status(&snap.stems, true).is_none());
    }

    /// Four stems (a stem file): four keys in the three's span, the same
    /// gap apart, EQ where it was; each key sets its own stem, and the
    /// fourth key's level counts for TOGGLE / VOLUME.
    #[test]
    fn a_four_stem_track_gets_four_keys() {
        let tags = opendeck_decode::TrackTags::default();
        let lay = layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)), true);
        let (three, four) = (stem_keys(&lay, 3), stem_keys(&lay, 4));
        assert_eq!(four.stems.len(), 4);
        assert_eq!((four.stems[0].min.x, four.stems[3].max.x), (three.stems[0].min.x, three.stems[2].max.x), "the same span");
        let gap = |k: &StemKeys| k.stems[1].min.x - k.stems[0].max.x;
        assert!((gap(&four) - gap(&three)).abs() < 0.01, "the same gap");
        assert!(four.stems.windows(2).all(|w| (w[0].width() - w[1].width()).abs() < 0.01 && w[0].max.x < w[1].min.x));
        assert_eq!(four.eq, three.eq);

        let ctx = egui::Context::default();
        let mut snap = DeckSnapshot::test(&tags);
        snap.stems = StemsView { state: StemsState::Ready, labels: crate::stems::labels(&["DRUMS", "BASS", "SYNTHS", "VOX"]), ..Default::default() };
        click(&ctx, &snap, &lay, lay.stems_key.center());
        assert_eq!(panel(&ctx), Panel::Stems);
        for k in 0..4 {
            let out = click(&ctx, &snap, &lay, four.stems[k].center());
            assert!(matches!(out.as_slice(), [Event::Ui(UiEvent::StemGain { stem, gain })] if *stem == k && *gain == 0.0), "key {k}: {out:?}");
        }
        snap.stems.gains[3] = 0.5;
        assert!(snap.stems.changed() && !snap.stems.all_on_or_off(), "the fourth stem's level counts");
        // A three-stem track ignores a level past its stems.
        let three_stems = StemsView { gains: [1.0, 1.0, 1.0, 0.0], ..Default::default() };
        assert!(!three_stems.changed());
    }

}

#[cfg(test)]
mod tick_tests {
    use super::OutPx;

    /// The beat ticks step with the waveform: on the squeezed 7" panel
    /// (0.741 output px per point) they take the waveform's quantised
    /// playhead, land on output pixel centres and are a whole pixel wide,
    /// so a scroll moves them a whole pixel at a time with the bars.
    #[test]
    fn ticks_sit_on_whole_output_pixels() {
        let px = OutPx { k: 800.0 / 1080.0, cols_per_px: 3180.0 / 632.0 };
        for col in [0.0, 1.3, 2.6, 1234.567] {
            let q = px.playhead(col);
            let steps = q / px.cols_per_px;
            assert!((steps - steps.round()).abs() < 1e-9, "playhead {col} → {q} is a whole pixel of scroll");
            assert!((q - col).abs() <= px.cols_per_px / 2.0 + 1e-9);
        }
        for x in [100.0f32, 100.3, 333.33] {
            let out = px.snap(x) * px.k;
            assert!((out - out.floor() - 0.5).abs() < 1e-3, "{x} → output {out} is a pixel centre");
        }
        assert!((px.width(1.0) * px.k - 1.0).abs() < 1e-6, "a 0.74 px tick is drawn one pixel wide");
    }
}

#[cfg(test)]
mod stick_band_preview_tests {
    /// A stick track's PREVIEW is the 3-band one when its `.2EX` beside the
    /// `.DAT` has a PWV6 section (as a CDJ-3000 draws it); a stick exported
    /// without `.2EX` files has none, and the row keeps the blue preview.
    #[test]
    fn a_stick_tracks_preview_comes_from_its_2ex() {
        let dir = tempfile::tempdir().unwrap();
        let dat = dir.path().join("ANLZ0000.DAT");
        std::fs::write(&dat, b"PMAI").unwrap();
        let ctx = egui::Context::default();
        assert!(super::rb_bands(&ctx, &dat).is_none(), "no .2EX: no 3-band preview");

        // PMAI header, then a PWV6 section: 20-byte header, 1 200 columns.
        let mut cols = Vec::new();
        for i in 0..1200u32 { cols.extend_from_slice(&[(i % 90) as u8, 40, 10]); }
        let mut sec = b"PWV6".to_vec();
        sec.extend_from_slice(&20u32.to_be_bytes());
        sec.extend_from_slice(&((20 + cols.len()) as u32).to_be_bytes());
        sec.extend_from_slice(&[0, 0, 0, 3, 0, 0, 4, 176]);   // entry size 3, 1 200 entries
        sec.extend_from_slice(&cols);
        let mut f = b"PMAI".to_vec();
        f.extend_from_slice(&28u32.to_be_bytes());
        f.extend_from_slice(&((28 + sec.len()) as u32).to_be_bytes());
        f.extend_from_slice(&[0; 16]);
        f.extend(sec);
        std::fs::write(dir.path().join("ANLZ0000.2EX"), &f).unwrap();

        let ctx = egui::Context::default();   // a fresh cache
        let bands = super::rb_bands(&ctx, &dat).expect("PWV6 read");
        assert_eq!(bands.len(), 1200);
        assert_eq!(bands[1], [1, 40, 10]);
        assert_eq!(bands[89], [89, 40, 10]);
    }
}

#[cfg(test)]
mod three_band_preview_tests {
    use super::three_band_stack;

    /// Columns of "About It" as a CDJ-3000 (cdj3k-emu, fw 3.22) draws them
    /// in its 46 px BROWSE preview: the PWV6 bytes it serves, and the tops of
    /// its blue, amber and white parts read off its screen.  The stack lands
    /// within a few pixels of the unit (its own drawing anti-aliases and
    /// rounds; the fit over the whole row was 2.9 px rms).
    #[test]
    fn three_band_columns_stack_as_on_the_unit() {
        let unit: [([u8; 3], [f32; 3]); 4] = [
            ([22, 30, 40], [8.0, 14.0, 24.0]),
            ([37, 29, 44], [11.0, 16.0, 26.0]),
            ([46, 31, 40], [16.0, 23.0, 36.0]),
            ([45, 23, 33], [15.0, 18.0, 20.0]),
        ];
        for (m, want) in unit {
            let got = three_band_stack(m, 46.0);
            // Blue and amber within 4 px; the white tops are thin anti-aliased
            // peaks that read noisily off the unit's screen (most of the fit's
            // error), so 10 px there.
            for (k, tol) in [(0, 4.0), (1, 4.0), (2, 10.0)] {
                assert!((got[k] - want[k]).abs() <= tol, "{m:?}: {got:?} vs the unit's {want:?}");
            }
            assert!(got[0] <= got[1] && got[1] <= got[2], "stacked, low at the bottom: {got:?}");
        }
        // Loud columns use most of the cell and never leave it; silence draws nothing.
        assert_eq!(three_band_stack([255, 255, 255], 46.0), [46.0; 3]);
        assert_eq!(three_band_stack([0, 0, 0], 46.0), [0.0; 3]);
    }
}

#[cfg(test)]
mod handheld_tests {
    use super::*;

    /// A handheld's panels: the whole 16:9 screen across the top at the
    /// panel's width, readouts in the rest; a 16:9 window has no split.
    #[test]
    fn a_handheld_panel_gets_the_screen_on_top_and_readouts_below() {
        let win = |w: f32, h: f32| Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h));
        let (s, below) = handheld_split(win(720.0, 720.0)).expect("square R36 Ultra splits");
        assert_eq!((s.min, s.width(), s.height()), (Pos2::ZERO, 720.0, 405.0));
        assert_eq!((below.min.y, below.height()), (405.0, 315.0));
        let (s, below) = handheld_split(win(640.0, 480.0)).expect("4:3 R36S splits");
        assert_eq!((s.height(), below.height()), (360.0, 120.0));
        assert!(handheld_split(win(1280.0, 720.0)).is_none(), "16:9: the screen fills it");
        assert!(handheld_split(win(800.0, 480.0)).is_none(), "the 7\" panel is near enough 16:9");
    }

    /// The other deck's panel: a header, its waveform, and its overview
    /// where the band is tall enough (not on the 4:3 R36S's 120 px).
    #[test]
    fn the_other_decks_panel_fits_both_handhelds() {
        let r = Rect::from_min_size(Pos2::new(0.0, 405.0), egui::vec2(720.0, 315.0));
        let l = peer_panel_layout(r);
        assert!(r.contains_rect(l.header) && r.contains_rect(l.wave) && r.contains_rect(l.overview));
        assert!(l.header.max.y <= l.wave.min.y && l.wave.max.y <= l.overview.min.y, "stacked, no overlap");
        assert!(l.wave.height() > 150.0, "the waveform gets most of it: {}", l.wave.height());
        let l = peer_panel_layout(Rect::from_min_size(Pos2::new(0.0, 360.0), egui::vec2(640.0, 120.0)));
        assert!(l.overview.is_negative() || l.overview.area() == 0.0, "no overview on a short band");
        assert!(l.wave.height() > 70.0, "{}", l.wave.height());
    }
}
