//! `OPENDECK_SCRIPT`: drive the deck from a timed list of actions, for
//! end-to-end tests that cannot reach the window (no keyboard, no touch).
//!
//! `OPENDECK_SCRIPT="4:sync; 4:jogmode=cdj; 12:jog=2x30; 22:shiftsync; 32:quit"`
//!
//! Each entry is `<seconds after start>:<action>`:
//!
//! | action | does |
//! |---|---|
//! | `sync` / `unsync` | SYNC on / off |
//! | `tempo=<±pct>` | move the tempo by that many percent (the pitch ± buttons) |
//! | `play` | PLAY |
//! | `jogmode=cdj` / `jogmode=vinyl` | JOG MODE (not saved) |
//! | `jog=<delta>x<frames>` | one jog delta per frame for that many frames |
//! | `shiftsync` / `snapgrid` / `gridreset` | the GRID ADJUST actions |
//! | `screen=browse` (`taglist`, `menu`, `stem-server`, `source`, `history`, `perform`, `perform-stems`, `playback`) | open that screen (`perform-stems`: PERFORM with the STEMS pads; `stem-server`: MENU → STEM SERVER) |
//! | `stems=<drums>,<vocal>,<harmonics>` (or four levels, in a 4-stem bank's order) | set the stem levels (0..1) |
//! | `source=<label>` | SOURCE: open the source whose label starts with it (`USB: CDJ2`, `USB`) and show BROWSE |
//! | `open=<row name>` | BROWSE: highlight the row with that name (or the first starting with it) and enter it |
//! | `select=<n>` | BROWSE: highlight row n |
//! | `category=<n>` | BROWSE on rekordbox: open category n (0 = ARTIST) |
//! | `search=<text>` | open SEARCH and type the text |
//! | `press=<BUTTON>` / `press=<BUTTON>:<ms>` | press a CDJ-3000 button by cdj3k-emu's name (`HOT_A`, `BEATLOOP_HALF`, `MENU`…), released after `ms` (200); 1000 ms or more is a long press |
//! | `hold=<BUTTON>` / `release=<BUTTON>` | hold a button until released (CALL_DELETE + a pad deletes it) |
//! | `rotary=<n>` | turn the rotary `n` detents (positive = down the list) |
//! | `lamps=<path>` | write the faceplate's lamps as cdj3k-emu reports them (JSON) |
//! | `shot=<path>` | save the next frame as a PNG and carry on |
//! | `seek=<seconds>` | NEEDLE SEARCH to that point of the loaded track |
//! | `deckview` | DECK VIEW: full deck ↔ screen only (the F key) |
//! | `layer` | dual deck (`--deck-b`): flip the screen to the other layer (the TAB key); the script moves with it |
//! | `quit` | exit the process (status 0) |
//!
//! `OPENDECK_SCRIPT_EPOCH=<unix seconds>` counts the times from that moment
//! instead of from the start, so several OpenDecks act together.
//!
//! The button actions use the emulator's names on purpose: one scenario
//! drives freedj and the emulated unit alike (`tools/cdj_parity.py`).

/// One parsed action.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Sync(bool),
    /// The pitch ± buttons: move the tempo by this many percent.
    Tempo(f32),
    Play,
    JogVinyl(bool),
    Jog { delta: i32, frames: u32 },
    Seek(f64),
    ShiftSync,
    SnapGrid,
    GridReset,
    Screen(String),
    Open(String),
    /// SOURCE: open the source row whose label starts with this.
    Source(String),
    Select(usize),
    Category(usize),
    Search(String),
    Press { button: String, ms: u32 },
    Hold(String),
    Release(String),
    Rotary(i32),
    Lamps(String),
    Shot(String),
    /// Stem levels in bank order (0..1): drums, vocal, harmonics, or a
    /// 4-stem bank's four.
    Stems(Vec<f32>),
    Quit,
    /// DECK VIEW: flip full deck ↔ screen only (the F key).
    DeckView,
    /// KEY SHIFT to this many semitones.
    KeyShift(i8),
    /// Dual deck: flip the screen to the other layer (TAB).
    Layer,
}

/// Parse a script; entries are sorted by time. Errors name the bad entry.
pub fn parse(src: &str) -> Result<Vec<(f64, Action)>, String> {
    let mut out = Vec::new();
    for entry in src.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let (t, act) = entry.split_once(':').ok_or_else(|| format!("{entry:?}: want <secs>:<action>"))?;
        let t: f64 = t.trim().parse().map_err(|_| format!("{entry:?}: bad time"))?;
        let act = act.trim();
        let a = match act {
            "sync" => Action::Sync(true),
            "unsync" => Action::Sync(false),
            "play" => Action::Play,
            "jogmode=cdj" => Action::JogVinyl(false),
            "jogmode=vinyl" => Action::JogVinyl(true),
            "shiftsync" => Action::ShiftSync,
            "snapgrid" => Action::SnapGrid,
            "gridreset" => Action::GridReset,
            "quit" => Action::Quit,
            "deckview" => Action::DeckView,
            "layer" => Action::Layer,
            _ if act.starts_with("tempo=") => Action::Tempo(act[6..].parse().map_err(|_| format!("{entry:?}: bad tempo step"))?),
            _ if act.starts_with("screen=") => Action::Screen(act[7..].to_string()),
            _ if act.starts_with("open=") => Action::Open(act[5..].to_string()),
            _ if act.starts_with("source=") => Action::Source(act[7..].to_string()),
            _ if act.starts_with("search=") => Action::Search(act[7..].to_string()),
            _ if act.starts_with("select=") => Action::Select(act[7..].parse().map_err(|_| format!("{entry:?}: bad row"))?),
            _ if act.starts_with("press=") => {
                let spec = &act[6..];
                let (button, ms) = match spec.split_once(':') {
                    Some((b, ms)) => (b, ms.trim().parse().map_err(|_| format!("{entry:?}: bad hold time"))?),
                    None => (spec, 200),
                };
                Action::Press { button: button.trim().to_ascii_uppercase(), ms }
            }
            _ if act.starts_with("hold=") => Action::Hold(act[5..].trim().to_ascii_uppercase()),
            _ if act.starts_with("release=") => Action::Release(act[8..].trim().to_ascii_uppercase()),
            _ if act.starts_with("rotary=") => Action::Rotary(act[7..].trim().parse().map_err(|_| format!("{entry:?}: bad detents"))?),
            _ if act.starts_with("lamps=") => Action::Lamps(act[6..].trim().to_string()),
            _ if act.starts_with("shot=") => Action::Shot(act[5..].trim().to_string()),
            _ if act.starts_with("seek=") => Action::Seek(act[5..].trim().parse().map_err(|_| format!("{entry:?}: bad seconds"))?),
            _ if act.starts_with("keyshift=") => Action::KeyShift(act[9..].trim().parse().map_err(|_| format!("{entry:?}: bad semitones"))?),
            _ if act.starts_with("stems=") => {
                let g: Vec<f32> = act[6..].split(',').map(|v| v.trim().parse::<f32>()).collect::<Result<_, _>>()
                    .map_err(|_| format!("{entry:?}: want stems=<drums>,<vocal>,<harmonics>"))?;
                if !(3..=4).contains(&g.len()) { return Err(format!("{entry:?}: want three or four stem levels")); }
                Action::Stems(g)
            }
            _ if act.starts_with("category=") => Action::Category(act[9..].parse().map_err(|_| format!("{entry:?}: bad category"))?),
            _ => {
                let spec = act.strip_prefix("jog=").ok_or_else(|| format!("{entry:?}: unknown action"))?;
                let (d, n) = spec.split_once('x').ok_or_else(|| format!("{entry:?}: want jog=<delta>x<frames>"))?;
                Action::Jog {
                    delta: d.trim().parse().map_err(|_| format!("{entry:?}: bad delta"))?,
                    frames: n.trim().parse().map_err(|_| format!("{entry:?}: bad frame count"))?,
                }
            }
        };
        out.push((t, a));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(out)
}

/// Move a script's times `since` seconds earlier: its clock started that
/// long before this process did. Actions already due run at once, in order.
pub fn shift(v: &mut [(f64, Action)], since: f64) {
    for (t, _) in v.iter_mut() { *t -= since; }
}

/// The script plus the jog deltas still to feed, one per frame.
#[derive(Default)]
pub struct Script {
    pending: std::collections::VecDeque<(f64, Action)>,
    jog: Option<(i32, u32)>,
}

impl Script {
    pub fn from_env() -> Option<Self> {
        let src = std::env::var("OPENDECK_SCRIPT").ok()?;
        match parse(&src) {
            Ok(mut v) => {
                // OPENDECK_SCRIPT_EPOCH=<unix seconds>: count the script's
                // times from that moment, not from this start, so decks in
                // separate processes act in the same frame (two pressing
                // PLAY together: tools/deckbench/pair.py).
                if let Some(epoch) = std::env::var("OPENDECK_SCRIPT_EPOCH").ok().and_then(|e| e.trim().parse::<f64>().ok()) {
                    let now = opendeck_types::time::SystemTime::now().duration_since(opendeck_types::time::UNIX_EPOCH)
                        .map(|d| d.as_secs_f64()).unwrap_or(epoch);
                    shift(&mut v, now - epoch);
                    log::info!("script: times from {epoch} ({:+.3} s from now)", epoch - now);
                }
                log::info!("script: {} actions", v.len());
                Some(Self { pending: v.into(), jog: None })
            }
            Err(e) => { log::error!("OPENDECK_SCRIPT: {e}"); None }
        }
    }

    /// Queue an action for `at` seconds after the start (a press's release).
    pub fn later(&mut self, at: f64, a: Action) {
        let i = self.pending.iter().position(|(t, _)| *t > at).unwrap_or(self.pending.len());
        self.pending.insert(i, (at, a));
    }

    /// The actions due by `elapsed` seconds, plus this frame's jog delta.
    pub fn step(&mut self, elapsed: f64) -> (Vec<Action>, Option<i32>) {
        let mut due = Vec::new();
        while self.pending.front().is_some_and(|(t, _)| *t <= elapsed) {
            let (_, a) = self.pending.pop_front().unwrap();
            if let Action::Jog { delta, frames } = a { self.jog = Some((delta, frames)); }
            due.push(a);
        }
        let jog = match self.jog {
            Some((d, n)) if n > 0 => { self.jog = if n > 1 { Some((d, n - 1)) } else { None }; Some(d) }
            _ => None,
        };
        (due, jog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_epoch_moves_the_times_by_how_long_ago_it_was() {
        let mut v = parse("3:play; 10:sync").unwrap();
        shift(&mut v, 4.0);
        let mut s = Script { pending: v.into(), jog: None };
        // 3 s after the epoch was 1 s before this start: due at once.
        assert_eq!(s.step(0.0).0, vec![Action::Play]);
        assert!(s.step(5.9).0.is_empty());
        assert_eq!(s.step(6.0).0, vec![Action::Sync(true)]);
    }

    #[test]
    fn parses_and_sorts() {
        let v = parse("12:jog=-3x4; 4:sync ;4:jogmode=cdj;30:quit").unwrap();
        assert_eq!(v, vec![
            (4.0, Action::Sync(true)), (4.0, Action::JogVinyl(false)),
            (12.0, Action::Jog { delta: -3, frames: 4 }), (30.0, Action::Quit),
        ]);
        assert!(parse("4 sync").is_err());
        assert!(parse("4:dance").is_err());
        assert!(parse("4:jog=2").is_err());
    }

    #[test]
    fn parses_the_browse_and_grid_actions() {
        let v: Vec<Action> = parse("1:screen=browse; 2:open=rekordbox; 3:select=4; 4:category=2; 5:search=ALO B; \
                                    6:shiftsync; 7:snapgrid; 8:gridreset; 9:unsync; 10:play; 11:jogmode=vinyl")
            .unwrap().into_iter().map(|(_, a)| a).collect();
        assert_eq!(v, vec![
            Action::Screen("browse".into()), Action::Open("rekordbox".into()), Action::Select(4),
            Action::Category(2), Action::Search("ALO B".into()), Action::ShiftSync, Action::SnapGrid,
            Action::GridReset, Action::Sync(false), Action::Play, Action::JogVinyl(true),
        ]);
        assert!(parse("1:select=x").is_err());
        assert!(parse("1:category=").is_err());
    }

    /// `layer` flips a dual deck's screen to the other layer, as TAB does.
    #[test]
    fn parses_tempo_steps() {
        let v: Vec<Action> = parse("20:tempo=2; 21:tempo=-0.5").unwrap().into_iter().map(|(_, a)| a).collect();
        assert_eq!(v, vec![Action::Tempo(2.0), Action::Tempo(-0.5)]);
        assert!(parse("1:tempo=up").is_err());
    }

    #[test]
    fn parses_layer() {
        let v: Vec<Action> = parse("4:layer; 5:play; 8:layer").unwrap().into_iter().map(|(_, a)| a).collect();
        assert_eq!(v, vec![Action::Layer, Action::Play, Action::Layer]);
    }

    /// `source=` opens a SOURCE row by its label (a stick: `USB: CDJ2`); the
    /// label keeps its spaces.  docs/testing/usb-stick-pull.md drives it.
    #[test]
    fn parses_source() {
        let v: Vec<Action> = parse("3:source=USB: CDJ2; 3.5:open=Contents").unwrap().into_iter().map(|(_, a)| a).collect();
        assert_eq!(v, vec![Action::Source("USB: CDJ2".into()), Action::Open("Contents".into())]);
    }

    #[test]
    fn parses_the_button_actions() {
        let v: Vec<Action> = parse("1:press=hot_a; 2:press=MENU:1500; 3:hold=CALL_DELETE; 4:release=call_delete; \
                                    5:rotary=-3; 6:lamps=/tmp/l.json; 7:shot=/tmp/s.png")
            .unwrap().into_iter().map(|(_, a)| a).collect();
        assert_eq!(v, vec![
            Action::Press { button: "HOT_A".into(), ms: 200 }, Action::Press { button: "MENU".into(), ms: 1500 },
            Action::Hold("CALL_DELETE".into()), Action::Release("CALL_DELETE".into()), Action::Rotary(-3),
            Action::Lamps("/tmp/l.json".into()), Action::Shot("/tmp/s.png".into()),
        ]);
        assert!(parse("1:press=PLAY:soon").is_err());
        assert!(parse("1:rotary=x").is_err());
        let mut s = Script { pending: parse("1:play; 3:quit").unwrap().into(), jog: None };
        s.later(2.0, Action::Release("CUE".into()));
        let order: Vec<f64> = s.pending.iter().map(|(t, _)| *t).collect();
        assert_eq!(order, vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn jog_feeds_one_delta_per_frame() {
        let mut s = Script { pending: parse("1:jog=2x3").unwrap().into(), jog: None };
        assert_eq!(s.step(0.5), (vec![], None));
        let (due, j) = s.step(1.0);
        assert_eq!((due.len(), j), (1, Some(2)));
        assert_eq!(s.step(1.1).1, Some(2));
        assert_eq!(s.step(1.2).1, Some(2));
        assert_eq!(s.step(1.3).1, None);
    }
}
