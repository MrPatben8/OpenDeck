# OpenDeck (FreeDJ-3000)

An open-source DJ media player, in Rust. One deck with a CDJ-3000's screen,
keys and behaviour (or the XDJ-1000MK2's, switchable in MENU → SCREEN) that
speaks Pro DJ Link, so it joins a network of CDJ-3000s, XDJs and rekordbox as
one more player:

- it takes a free player number;
- it follows the master tempo, or takes master and the real decks follow it;
- it browses and loads from the other players' media;
- it serves its own music, which a CDJ-3000 lists, loads and plays with
  OpenDeck's beat grid, waveforms, key, hot cues and memory cues.

It ships as **OpenDeck DJ** for iPad and iPhone on the
[App Store](https://apps.apple.com/app/id6807472453), and as prebuilt
releases for Linux (x86_64 and aarch64, including the Raspberry Pi), Windows,
macOS and Android. Rendering is on the GPU (wgpu: Vulkan, Metal, or GL), with
an SDL backend for boards as small as a Pi Zero W. Frames are paced from the
display, and the audio engine runs on its own real-time thread.

How it got here:

- [I cloned an XDJ-1000 and it runs on a Raspberry Pi](https://audiodestrukt.com/blog/posts/cloning-an-xdj-1000.html)
- [My XDJ clone grew a CDJ-3000 screen](https://audiodestrukt.com/blog/posts/freedj-cdj-3000-skin.html)

> **"The CDJ-3000 costs $2,400. A Raspberry Pi 5 costs $80."**

---

## What is this?

The CDJ is the industry-standard DJ media player, found in every serious club
and festival worldwide. It is also a closed, proprietary device that costs
thousands of dollars, requires Pioneer's ecosystem to unlock basic features,
and charges recurring subscription fees for music analysis software.

OpenDeck reimplements the deck from the outside in. Nothing of Pioneer's is in
it: no firmware, no code, no imagery.

- **Screens:** the XDJ-1000MK2 screen was laid out from photographs of a real
  unit. The CDJ-3000 screen and faceplate were measured in pixels against an
  emulated CDJ-3000 showing the same state.
- **Controls** are drawn procedurally.
- **Protocols** come from the public reverse-engineering work of the open
  source community ([dysentery](https://github.com/Deep-Symmetry/dysentery),
  [beat-link](https://github.com/Deep-Symmetry/beat-link),
  [crate-digger](https://github.com/Deep-Symmetry/crate-digger)) and from
  packets captured off the units: a real XDJ-1000MK2 on the desk and an
  emulated CDJ-3000 on a private network.

This project takes the position that DJ equipment protocols are
infrastructure, not intellectual property. It is not a "compatible" or
"inspired by" product. It is a direct alternative, designed to be
interoperable with Pioneer hardware on the same network.

---

## Status

**On the App Store and in daily use next to a real XDJ.** The full feature
list, by area, with what has been tested where, is
**[docs/FEATURES.md](docs/FEATURES.md)**. What changed when is in
[CHANGELOG.md](CHANGELOG.md).

### Features

Everything below works today unless marked 🧪 (built and tested, but not yet
on real hardware, or experimental) or 📋 (planned). The table version, with
what was tested where, is [docs/FEATURES.md](docs/FEATURES.md).

**Playing**
- PLAY / CUE with hold-to-preview and back-cue; AUTO CUE with a level setting.
- Hot cues (A–D on the XDJ screen, A–H on the CDJ-3000 faceplate) in
  rekordbox's colours, and memory cues.
- Loops: IN / OUT (IN/CUE), RELOOP / EXIT, beat loops 1/2–16, BEAT JUMP,
  QUANTIZE for cues and loops.
- SLIP: loops, held hot cues and scratches; the track runs on underneath.
- Jog wheel in VINYL (scratch) or CDJ (nudge) mode, one turn = one record
  turn; a paused jog plays the audio under the playhead; drag the big
  waveform to seek.
- DVS: a Serato Control Vinyl on a turntable plays the deck through an
  audio interface (MENU → DVS: ABS, REL or INT). As a plugin, the timecode
  comes in on the plugin's audio input.
- Tempo ±6 / ±10 / ±16 / WIDE, MASTER TEMPO key lock, and KEY SHIFT
  (±1 semitone a tap, up to an octave).
- Three key-lock engines: Rubber Band R3 (default), Bungee, and WSOLA for
  low-power boards. All three hold a tone within 0.2 cents from −16 % to
  +16 %.
- OUTPUT GAIN: 0 to −30 dB, never a boost, ramped so a change never clicks.
- AES67 network output (`OPENDECK_OUT=aes67`): straight into a networked
  mixer, no sound card, on the mixer's PTP clock. A multi-layer deck sends
  one stream per layer (`OpenDeck <host> A` … `D`), each on its own mixer
  channel.

**Tracks and library**
- MP3, AAC/M4A, ALAC, FLAC, WAV, AIFF and OGG Vorbis; any sample rate;
  16–32-bit integer and float. Details: [docs/AUDIO-FORMATS.md](docs/AUDIO-FORMATS.md).
- Instant load: playable once 4 s past the cue are decoded, the rest
  streams in behind playback.
- BROWSE a music folder, LOAD, LOAD PREVIOUS TRACK, TAG LIST, track INFO,
  cover art, and SEARCH with the on-screen keyboard. BROWSE remembers its
  place per source, across launches.
- USB drives plugged into the device, hot-plugged and safe to pull.
- rekordbox USB sticks by rekordbox's categories (ARTIST, ALBUM, TRACK,
  KEY, PLAYLIST, HISTORY, FOLDER), with its beat grids, hot and memory cues
  (colours and comments), hot and memory loops, phrases, preview waveforms
  and covers.
- **Stems:**
  - OverCue-prepared stems, from a local stick or a linked player's USB / SD,
    with mute / solo / level per stem. They play about 0.15 s after a load.
  - Native Instruments stem files (`.stem.m4a` / `.stem.mp4`): their four
    stems, named as the file names them, local or over LINK.
  - Three or four stems from a split on the device (MENU → STEM SPLIT).
  - 🧪 Split on the device with HTDemucs when a track has none, from the
    playhead outward (Linux desktop, Raspberry Pi 5, iPad).
  - 🧪 Live stems from another OpenDeck, which splits from this deck's
    playhead.
  - 🧪 A stemd server, so CDJ-3000s running cdj3k-mods get stems split by
    OpenDeck; and a stemd client for stems from a GPU box.
- 📋 rekordbox's colour waveforms, cue comments on screen, OpenDeck cues
  saved across launches, OneLibrary sticks, sorting / TRACK FILTER / KEY
  SYNC.

**Analysis** (for tracks rekordbox has not analysed)
- BPM and beat grid: 222 of 226 tempos exact on a test stick, grids a median
  1.3 ms from rekordbox's. rekordbox's own grid and cues win when present.
- GRID ADJUST: SNAP GRID, SHIFT GRID (folds a synced nudge into the grid),
  reset.
- Key detection (72 % exact against rekordbox on a house stick).
- Phrases (Intro, Up, Down, Chorus, Outro…) drawn under the overview in
  rekordbox's colours, from the stick's analysis or OpenDeck's own.
- Detail and overview waveforms in BLUE, RGB or 3BAND, and the blue / RGB /
  3-band waveforms other players fetch, fitted to rekordbox's.
- A track is analysed once and cached.

**Screens and controls**
- The CDJ-3000 screen and faceplate (the default), or the XDJ-1000MK2 screen
  (MENU → SCREEN). LIGHT MODE puts either on a white ground.
- iPhone and Android phone: two landscape pages, SCREEN and CONTROLS.
- MENU → ABOUT: version, support address and every network address.
- Keyboard control on the desktop, touch everywhere, USB MIDI controllers
  in `controllers.toml` with LED feedback (Numark DJ2Go preset).
- A Pi boots straight into the deck: splash, then fullscreen with no
  desktop (`deploy/pi/autostart/install.sh`); `OPENDECK_APPLIANCE=1` for
  the hardware deck.
- 🧪 PCF8574 I2C button boards; a CDJ-3000 as OpenDeck's control surface
  (HID over LINK); the CDJ-3000's own panel over its sub-CPU SPI device;
  OpenDeck as firmware for the cdj3k-emu emulator.

**Pro DJ Link**
- Joins the network as a player, with PLAYER No. AUTO picking a free number
  the way a CDJ does.
- SYNC to the master's tempo and phase; MASTER handoff both ways; takes
  master by itself when playing with no master on the network.
- Browse and load from other players' USB / SD and from rekordbox, with
  their grids, cues, loops, phrases, preview waveforms and covers.
- Read a CDJ-3000's USB over LINK.
- Serve its own music: a CDJ-3000 browses OpenDeck (ARTIST, ALBUM, TRACK,
  KEY, PLAYLIST, HISTORY, FILE NAME), loads its tracks and plays them with
  OpenDeck's waveforms, grid, key and cues.
- The CDJ-3000's WAVEFORM view (the master's waveform stacked above ours),
  and our waveform in other CDJ-3000s' WAVEFORM view when we are master.
- For lighting, video and timecode tools: the playing track's analysis from
  the moment it loads, and CDJ-3000 Absolute Position packets every 30 ms.
- 🧪 FOLLOW (`--follow N`): a silent mirror of another player, showing what
  it loads, its playhead, PLAY, pitch, MASTER and SYNC.
- Works over Wi-Fi or ethernet, and survives iOS backgrounding.
- 📋 DJM mixer channel assignment.

**Platforms**
- Linux x86_64 / aarch64, Windows, macOS, Android and iOS from one `v*` tag;
  OpenDeck DJ on the App Store.
- Raspberry Pi 5 at 60 fps; Pi Zero W at 50 fps (below).
- 🧪 A VST3 / CLAP plugin: the deck inside a DAW, any number of decks per
  host, Pitch, Play, Cue and Platter automatable for juggling and
  scratching. Built for Linux, Windows and macOS (universal) on every
  release; tried in a host on Linux so far.
- 📋 Running on a CDJ-3000 itself.

**What has been tested on what:**
- **Real XDJ-1000MK2:** every sync and master row.
- **Emulated CDJ-3000** (Pioneer's firmware 3.22, on a private network
  segment):
  - It browses OpenDeck by artist, album, track, key and playlist.
  - It loads a track and plays it with OpenDeck's waveforms, grid, key, hot
    cues and memory cue, and its hot cue pads jump to them.
  - Sync and SHIFT GRID work against it.
  - Our position packets match its byte for byte.
- **Physical CDJ-3000:** not on this network yet. **Own one?** Ten minutes and
  a Python script would settle it:
  [docs/testing/cdj-3000-interop.md](docs/testing/cdj-3000-interop.md).

**Next:**
- rekordbox's colour waveforms, read from sticks and passed through to CDJs
  (its hot cue colours and loops already are).
- A set of test sticks covering everything rekordbox writes.
- Cues set on OpenDeck saved across launches.
- The remaining CDJ-3000 screen work:
  [docs/TODO-cdj-3000.md](docs/TODO-cdj-3000.md).
- Mods: OpenDeck as an engine, with the CDJ-3000 and XDJ-1000MK2 players
  (and community ones) as mods that can never reach the audio path.
  Proposal: [docs/design/mods.md](docs/design/mods.md).
- A hardware control surface and a sampler deck.

---

## Hardware targets

**Raspberry Pi 5.** The reference board. 60 fps with 0.12 ms frame jitter,
about 0.6 of one core while playing with key lock on. wgpu runs on DRM/KMS
with no X server. A Pi 4 runs it too, with the timestretcher taking most of a
core. A Pi Zero W (one ARMv6 core) plays cleanly on the SDL renderer with the
WSOLA key lock. Measured 2026-11-24 on the current build (60 s MP3, key lock
on, no audio dropouts in any run):

| Pi Zero W, playing | XDJ layout (1024×600) | CDJ-3000 layout (1280×830) |
|---|---|---|
| Straight to the screen (KMSDRM, no desktop) | **50 fps**, 20 ms a frame | 21 fps, 47 ms a frame |
| Under the desktop (labwc) | 18 fps | 11 fps |

**R36 handhelds** (RK3326, experimental). The R36S / R36 Ultra family gets a
build for their older system images and a port zip on every release (ArkOS,
dArkOS, ROCKNIX, EmuELEC), with the pad as the deck's controls:
`deploy/r36/README.md`. Run on an R36 under EmuELEC 4.7 at ~58 fps, on DJ
Link beside an XDJ-1000MK2 through a USB Ethernet adapter.

On a Zero W, run it without the desktop and with `OPENDECK_SKIN=xdj`.
Bring-up, build and the gaps to expect are in
**`docs/reference/raspberry-pi.md`**. Measurements are in
**`docs/BENCHMARKS.md`**.

**iPad and iPhone.** The same crates build into the iOS app (`ios/`),
rendering through Metal. Pro DJ Link works over Wi-Fi or a USB ethernet
adapter with no special entitlement.

**Desktop and Android.**
- Any Linux, Windows or Mac machine runs it.
- Android runs it as an APK (not on Google Play).

**A control surface.** Today the controls are:
- any USB MIDI controller, mapped in `controllers.toml`;
- PCF8574 I2C button boards on the Pi.

The ADK-1000 panel board (RP2350 hub) is generated and routed but not made
([hardware/](hardware/README.md)).

**Display: any screen.**
- The CDJ-3000 screen is drawn at the unit's 1280×720 and scales to any
  window.
- The XDJ-1000MK2 layout is 1024×600.
- Both are laid out in fractions of the screen.

---

## Building

### Dependencies

```bash
# Debian/Ubuntu
sudo apt install libasound2-dev libvulkan-dev libwayland-dev \
                 libxkbcommon-dev librubberband-dev \
                 pkg-config build-essential

# Optional: poppler-utils, for `make reference`
sudo apt install poppler-utils

# Raspberry Pi (additionally)
sudo apt install mesa-vulkan-drivers
```

Rubber Band is linked dynamically. If you upgrade `librubberband` the existing
binary keeps its old soname and fails at startup with
`error while loading shared libraries: librubberband.so.N`. Cargo does not
notice, because no Rust source changed — force a relink with `make relink`.

### Rust toolchain

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

### Compile and run

```bash
git clone https://github.com/audiodestrukt/freedj-3000
cd freedj-3000
make run TRACK=/path/to/track.mp3
```

`make` on its own lists every target. The underlying commands are plain cargo —
`make build` is `cargo build --release -p opendeck-app` and nothing more.

### Releases (all platforms)

One tag builds every platform and publishes them together on one release,
"OpenDeck X.Y.Z" (marked latest), via `.github/workflows/release.yml`:

```bash
git tag v0.4.0 && git push origin v0.4.0
```

That release has the Linux tarballs, the Windows zip, the macOS zip, the
Android `.apk` and the iOS `.ipa`, and the same run uploads the iOS build to TestFlight (the version
must be higher than the last TestFlight upload). It is the only way a release
is published, so every release carries every platform. The per-platform tags
below (`linux-v*`, `win-v*`, `mac-v*`, `android-v*`, `ios-v*`) only build (and
`ios-v*` uploads to TestFlight); they publish nothing. For a tag that already
exists: `gh workflow run release.yml --ref v0.3.8`.

### Linux (prebuilt)

The [Releases page](https://github.com/audiodestrukt/freedj-3000/releases)
has `OpenDeck-<version>-linux-x86_64.tar.gz` and `…-linux-aarch64.tar.gz`
(Pi 3 / 4 / 5 / Zero 2 W on a 64-bit OS). Unpack, `./opendeck track.mp3`;
details in the bundled `README-LINUX.txt`. The binaries link only ALSA and
SDL2 from the system (Rubber Band and Bungee are built in) against glibc
2.36, so they run on Debian 12, Ubuntu 22.04, Raspberry Pi OS Bookworm or
newer:

```bash
sudo apt install libasound2 libsdl2-2.0-0 mesa-vulkan-drivers
```

Built by `.github/workflows/linux.yml` for every `v*` release; a `linux-v*`
tag or a manual run builds the tarballs as run artifacts only:

```bash
git tag linux-v0.3.0 && git push origin linux-v0.3.0
```

The 32-bit Pi Zero W / Pi 1 build needs a sysroot copied off the Pi, so it
stays local: `deploy/pi/cross/build.sh armv6` (see
`docs/reference/raspberry-pi.md`).

### Windows

Prebuilt: the [Releases page](https://github.com/audiodestrukt/freedj-3000/releases)
has `OpenDeck-<version>-windows-x64.zip` (unzip, run `opendeck.exe track.mp3`;
details in the bundled `README-WINDOWS.txt`). It is built by
`.github/workflows/windows.yml` for every `v*` release (a `win-v*` tag builds
it as a run artifact only):

```bash
git tag win-v0.3.0 && git push origin win-v0.3.0
```

Building locally needs only rustup and the Visual Studio Build Tools
("Desktop development with C++" — MSVC compiles the vendored Rubber Band and
Bungee); no other system libraries. Then `cargo build --release -p opendeck-app`.

### macOS

Prebuilt: the [Releases page](https://github.com/audiodestrukt/freedj-3000/releases)
has `OpenDeck-<version>-macos-universal.zip`: one `OpenDeck.app` for Apple
Silicon and Intel, macOS 11 or newer. It is ad-hoc signed, not notarized, so
the first launch needs right-click → Open (or
`xattr -dr com.apple.quarantine OpenDeck.app`). Double-clicking opens an empty
deck; to open a track straight away run
`OpenDeck.app/Contents/MacOS/opendeck track.mp3` from Terminal. Details in the
bundled `README-MAC.txt`. It is built by `.github/workflows/macos.yml` for
every `v*` release (a `mac-v*` tag builds it as a run artifact only):

```bash
git tag mac-v0.4.0 && git push origin mac-v0.4.0
```

Building locally needs only rustup and the Xcode command-line tools; then
`cargo build --release -p opendeck-app`.

### Android

Prebuilt: the [Releases page](https://github.com/audiodestrukt/freedj-3000/releases)
has `OpenDeck-DJ-<version>-android.apk` (arm64 phones and tablets, plus x86_64
for the emulator; Android 8.0 or newer, Vulkan or GLES 3.1). Install it from
the device; it is not on Google Play. Tracks go in the shared **Music** folder
(the app asks for music access on first launch); the demo track is seeded into
`Music/OpenDeck`. A phone gets the two landscape pages, a tablet the portrait
deck, as on iOS. Built by `.github/workflows/android.yml` for every `v*`
release (an `android-v*` tag builds it as a run artifact only):

```bash
git tag android-v0.4.0 && git push origin android-v0.4.0
```

There is no Gradle project: it is a NativeActivity (`crates/app/src/android.rs`)
and `deploy/android/build.sh [VERSION] [ABI...]` builds the APK with cargo-ndk
and the SDK's aapt2 / zipalign / apksigner. Locally it needs the Android SDK +
NDK, `cargo install cargo-ndk` and `rustup target add aarch64-linux-android
x86_64-linux-android`. Release builds are signed with
`~/private_keys/android-release.jks` (in CI, the `ANDROID_KEYSTORE_BASE64` /
`ANDROID_KEYSTORE_PASSWORD` secrets); never replace that key, or installed
copies stop accepting updates. Dev switches that are env vars on the desktop
go in a system property: `adb shell setprop debug.opendeck.env "OPENDECK_IDLE_FPS=0"`.
USB MIDI controllers are not supported on Android yet. A USB drive (rekordbox
stick) shows as `USB: XXXX-XXXX ALLOW ACCESS` until the app has "All files
access" (Android 11+); opening the row goes to that setting.

### Keyboard

The keyboard stands in for the deck's buttons on a desktop.

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `Enter` | CUE (momentary): set / return-to-cue / hold to preview |
| `,` / `.` | Jog: nudge (playing) / scrub (paused) |
| `V` | Jog mode: VINYL ↔ CDJ |
| `←` / `→` | Seek ±10 seconds |
| `+` / `−` / `0` | Tempo +1 % / −1 % / back to 0 % |
| `K` `S` `Y` `M` | MASTER TEMPO · SLIP · SYNC · MASTER |
| `R` · hold `Shift`+`R` | REV: reverse play on / off · SLIP REV (reverse while held, then on where forward play would be) |
| `W` / `E` · `Shift`+`W` / `E` | BEAT JUMP ◀ / ▶ · the jump value down / up (CALL/DELETE + BEAT JUMP) |
| `N` · `[` / `]` · `Delete` | Memory cue: set · CALL previous / next · delete |
| `A` | GRID ADJUST (the arrows then move the grid) |
| `Z` / `X` | Zoom the enlarged waveform in / out |
| `C` | Waveform colour: RGB → 3 BAND → BLUE |
| `T` | TIME ↔ REMAIN |
| `P` | Phase meter: beat boxes ↔ master alignment |
| `F` | DECK VIEW: the whole deck (jog, keys, fader) ↔ the screen alone (also MENU → DECK VIEW; saved) |
| `B` `L` `I` `U` | BROWSE · TAG LIST · INFO · MENU/UTILITY |
| `O` · `H` | SOURCE · LOAD PREVIOUS TRACK |
| `/` | SEARCH; then type, `Backspace` deletes, `Esc` leaves |
| in a list: `↑`/`↓` · `Enter` · `Backspace` · `G` | Move · open / **load track** · back · TAG TRACK |
| `Q` / `Esc` | Quit (`Esc` closes an open screen first) |

The deck's look is chosen in MENU → SCREEN, or at launch with
`OPENDECK_SKIN=cdj3000` (or `xdj1000mk2`); MENU → LIGHT MODE (or
`OPENDECK_LIGHT=1`) puts it on a white ground. The CDJ-3000 screen is the
default everywhere except on phones, which keep the XDJ-1000MK2 layout. The CDJ-3000 screen comes with
its hardware buttons. On the Mac, Windows and the iPad it is the whole top
panel (the default; `--screen-only` drops it on the desktop), every key where
the unit has it: the screen keys above the screen, hot cues under it (hold CALL /
DELETE and press a pad to delete one), loops, BEAT JUMP, TRACK SEARCH and
SEARCH down the left, CALL / DELETE / MEMORY over the jog, SYNC / MASTER,
the tempo keys and the fader down the right. On Linux the default is the
screen with SOURCE / BROWSE / TAG LIST / SEARCH / MENU and BACK / TAG TRACK /
the rotary either side of it (`--faceplate` for the whole panel). `F` or
MENU → DECK VIEW switches between the two at any time, and the choice is
saved. `--fixed-screen` (or `OPENDECK_FIXED_SCREEN=1`) holds the deck at
the CDJ-3000 screen, screen only, and takes SCREEN and DECK VIEW out of
MENU (`F` does nothing), for a deck built around one screen. The first window is scaled down to fit a smaller screen.

**USB sticks.** Mounted removable media appear as `USB: <label>` rows at the
top of the browser (re-scanned once a second, so hot-plug works). A rekordbox
stick is detected by its `PIONEER/rekordbox/export.pdb` and browses by
rekordbox's categories (on the CDJ-3000 screen: ARTIST, ALBUM, TRACK, KEY,
PLAYLIST, HISTORY, FOLDER, with BPM/KEY columns and each track's preview
waveform), with rekordbox's grids and cues; anything else browses as
folders. Pulling the stick is safe: the loaded track is already in memory,
and if you were browsing the stick the deck goes back to SOURCE.
`--hide-local` (or `OPENDECK_HIDE_LOCAL=1`) takes the deck's own folder off
SOURCE and the browser, so only sticks and LINK are offered.
On a headless Pi install the appliance automount once
(`sudo deploy/pi/usb-automount/install.sh`, udev + systemd, read-only mounts
under `/media/usb`), see `docs/reference/raspberry-pi.md`.
To have a Pi boot straight into the deck, run
`deploy/pi/autostart/install.sh` once: a boot splash, then OpenDeck
fullscreen with no desktop, restarted if it stops, sound on a USB
interface (`deploy/pi/autostart/README.md`).

### Touch screen

On the iPad, iPhone and Android the screen is the panel; on the desktop the
mouse stands in for a finger. Press or drag on the overview to needle-search; drag the
enlarged waveform to jog; scroll over it to zoom; the on-screen keys and
panels (BROWSE, BEAT LOOP, hot-cue pads, the SEARCH keyboard…) respond to a
tap; the few still inert, like TRACK FILTER, are in the TODO list. Every input — keys and touch alike — is an `Event` on one bus applied in
`DeckApp::apply`; see `docs/INPUT_PLAN.md`.

### Controllers

Any class-compliant USB MIDI controller, and PCF8574 I2C button boards on
the Pi, are mapped to deck actions in `controllers.toml`, with LED feedback
([docs/hardware/control-surfaces.md](docs/hardware/control-surfaces.md)). A
**Numark DJ2Go** is the built-in preset (full map in
`docs/reference/dj2go-midi-map.md`): play, cue, sync, loop in/out, pitch
fader, jog, browse knob and load. `--deck A` (default) or `--deck B` picks
which side of the controller drives this instance, so two OpenDeck instances
can share one DJ2Go. To map a different controller, run
`opendeck --midi-learn`: pick the controller, then press each control as it
asks (Enter skips one); it writes the mapping into `controllers.toml`. By
hand: run with `RUST_LOG=opendeck_app::surface=debug`; every message is logged.

### Key-lock engine

Master tempo runs through Rubber Band R3 by default: the best-sounding
open-source stretcher, and the single biggest CPU cost on a Pi 4 (about 0.7
of a core). `OPENDECK_STRETCH=bungee` switches to [Bungee](https://github.com/kupix/bungee)
(vendored, MPL-2.0), an adaptive phase vocoder at roughly a sixth of the
cost. `OPENDECK_STRETCH=wsola` is the engine for boards that cannot afford
either: a time-domain WSOLA (the SoundTouch family old Mixxx used), pure
Rust, a sixth of Bungee again, with that family's sound at large ratios.
With master tempo off it is a plain varispeed read. Compare them on your
own tracks, master tempo on, blind:

```bash
cargo run --release -p opendeck-app --example stretch_ab -- track.mp3 /tmp/ab 0.92,1.08
make perf        # all three engines' real-time factors on this machine
```

### Render backend

wgpu (Vulkan / Metal / GL) draws the deck on the desktop, the Pi 4/5 and
iOS.  Boards whose GPU stops at OpenGL ES 2.0 (Pi Zero / Zero 2 W / Pi 3) or
a bare KMSDRM appliance use the SDL2 backend instead: build with
`--features renderer-sdl` and run with `OPENDECK_RENDERER=sdl`.  Same screen,
pixel-for-pixel on the waveforms (`tools/render-parity.sh`); see
`docs/reference/raspberry-pi.md`.

### Pro DJ Link

OpenDeck is a Link peer.

**Player number.** It announces itself on UDP 50000 and claims a free player
number the way a CDJ does. PLAYER No. AUTO tries 4, 5, 6, 3, 2, 1 in that
order, keeps the number it gets, and moves if another player takes it.
`--player N` (or `OPENDECK_PLAYER`) fixes the number, 1–6; 5 and 6 work only
on an all-CDJ-3000 network.

**What it sends:**
- beats on 50001, from the audible position;
- status on 50002: the CDJ-3000's long form, with the active loop, and the
  short form to older players;
- CDJ-3000 Absolute Position packets every 30 ms, carrying the playhead, the
  track length, the pitch and the BPM. They go to each device, as a CDJ-3000
  sends them.

**Sync.** It listens on 50001 and 50002. SYNC follows the master's tempo and
phase. MASTER hands over both ways with a real XDJ. While synced, a jog nudge
is kept as a phase offset, as a CDJ does, until SYNC is pressed again or
SHIFT GRID writes it into the grid.

**FOLLOW (a mirror of a real deck).** `--follow N` (or `OPENDECK_FOLLOW=N`;
a plugin deck's saved `follow`, which Overdeck's `follow = N` sets) makes the
deck a screen for Link player N instead of a player. It loads whatever that
player loads, over LINK, never plays it, and draws its playhead, PLAY,
pitch, MASTER and SYNC. It only listens: it sends no beats or status and
never takes master, and its own controls do nothing. It takes PLAYER No.
AUTO whatever number it was given, so it never holds the number it mirrors. A CDJ-3000 reports its
playhead in ms; an older player (XDJ-1000, CDJ-2000NXS2) only which beat it
is on and when each beat lands, so the mirror is on the grid at every beat
and runs on at the pitch in between. A cue or a scratch inside one beat
shows at the next, and paused it shows the reported beat. An original
CDJ-2000 (before the nexus) names no beat at all, so its mirror shows the
track and PLAY but cannot place the playhead; a CDJ-1000 is not on Link.
Link carries no audio: the real deck's sound goes by cable.

**🧪 Dual deck (two layers behind one screen).** `opendeck a.mp3 --deck-b b.mp3`
runs two whole decks in one window: each has its own track, transport and
audio, and is its own Link player. One layer at a time has the screen: its
waveform is the main one and the screen's controls and jog drive it. The other
plays on behind and is drawn in the CDJ-3000 WAVEFORM view's stacked strip,
named by its letter, title and tempo (`B  Second Track · 125.0`). **TAB**
flips: the other layer comes to the front, and neither stops or skips. Layer B
starts paused at its cue. Up to four layers: `--deck-c c.mp3 --deck-d d.mp3`;
then TAB goes on to the next layer (A → B → C → D), Shift+TAB back, F1-F4
straight to one, and the layer you flipped from is the one shown behind (the
outgoing and incoming pair). `--audio-device-b <name>` sends B to its own sound
card (two outputs into a mixer); without it both share `--audio-device`. No
crossfader: the layers go out as two decks do. Not yet: MIDI controllers drive
layer A only, and Link reaches both layers by broadcast but a peer's unicast
(status, a master handoff) only one, until the layers share one Link stack;
see [design/dual-deck.md](docs/design/dual-deck.md).

`OPENDECK_LINK_IFACE=<iface>` pins Link to one network interface, for example
a private bridge to an emulated deck, or `lo` to share the machine with
[Deckbench](docs/testing/deckbench.md). `OPENDECK_LINK_ADDR=127.0.0.N` makes
an OpenDeck its own device on the loopback, so several on one machine reach
each other as separate players (`make link-pair-suite`).

**Media from other players.** The LINK rows in SOURCE list every peer's media
slots the way a player does ("3 USB: OPENDECK", players and a rekordbox laptop
in LINK mode). OpenDeck browses their categories over Pioneer's dbserver
protocol and loads the audio over NFSv2.

**OpenDeck as a media source.** The app serves its music folder the same way.
It runs a dbserver on TCP 1051 (12523 tells players where to find it) and an
NFSv2 server. A background analysis fills in each track's tags, duration,
tempo, key, beat grid, waveforms (blue, RGB and 3-band), phrases and cover
art, and caches them after the first launch. A CDJ-3000 then lists the
folder in SOURCE, browses it by artist, album, track, key, playlist, history
and matching, and loads from it. It shows OpenDeck's hot and memory cues.

**The playing track.** Whatever OpenDeck is playing is served under the ID its
status names, from the moment it loads, even when the file came from a stick
or the Files app. Other players and lighting controllers can then look up its
grid, waveforms and phrases. A grid adjusted on the deck is the grid they get.

`OPENDECK_SERVE=0` turns the media source off. `opendeck-serve <dir>` is the
stand-alone server. Wire details, rekordbox quirks and test recipes are in
`docs/reference/prodj-link-media.md`.

Two instances on one machine link to each other:

```bash
make link-pair                     # two decks, same track
make link-pair TRACK2=other.mp3
```

For single-machine testing without real hardware:

```bash
python3 tools/send_beat.py 130.0 127.0.0.1 50002   # or: make two-deck BPM=130
```

With a real deck, connect it and this machine to the same switch, or use a
direct ethernet cable (Pioneer decks auto-negotiate crossover). Start
playback on the deck and run `make dev`. Every packet received on
50000–50002 is logged in full hex.

---

## Testing

```bash
cargo test --workspace      # ~355 tests, no hardware or network needed
make perf                   # key-lock engines' real-time factors on this machine
make test-shift-grid        # end-to-end: SYNC + SHIFT GRID against an emulated CDJ-3000
tools/cdj_parity.py --track T --out DIR   # the CDJ-3000 skin against the emulated unit, key by key
```

The tests are hermetic. They build their own fake USB sticks and rekordbox
exports and never scan the machine's real drives.

**Deck harness.** The deck runs headless in tests (`deck_harness`), with the
real audio processor and no window or sound card. A test presses keys as a DJ
would and checks what is heard: SLIP returning after a hot cue, a loop
wrapping, TEMPO RANGE.

**Protocol tests** check replies byte for byte against captures from an
emulated CDJ-3000: track rows, cue lists, position packets.

**Link checks** run against [Deckbench](docs/testing/deckbench.md), which
simulates players and a mixer on the loopback.

**End-to-end against the emulator.** These need a private Link bridge and the
emulator (setup in
[docs/design/cdj-grid-adjust.md](docs/design/cdj-grid-adjust.md)); without
them they report SKIP and exit 77.

**Scripts.** `OPENDECK_SCRIPT` drives the app from a timed script, such as
`"1:play; 3:sync; 12:press=HOT_A; 26:shiftsync; 36:quit"`; see
`crates/app/src/devscript.rs`. Its `press=` actions take the emulator's button
names, so `tools/cdj_parity.py` runs one scenario on OpenDeck and on the
emulated CDJ-3000 and compares their screens and lamps
([docs/testing/cdj-3000-parity.md](docs/testing/cdj-3000-parity.md)).

---

## Architecture

The project is a Cargo workspace. Each crate has a single responsibility.

```
crates/
  types/        — Core traits and types shared by every crate
  decode/       — Audio decoding via Symphonia (MP3, AAC, ALAC, FLAC, OGG, WAV, AIFF; FLAC vendored for 32-bit)
  analysis/     — Beat grid, key, phrases, waveforms (offline and streaming)
  minibpm-sys/  — MiniBPM, the first tempo guess, ported to Rust (the C++ kept to test against)
  engine/       — Real-time audio transport
  timestretch/  — Key lock (Rubber Band R3, Bungee, WSOLA), speed change and resampling
  transport/    — CUE / PLAY rules as a pure state machine, checked against behaviour specs
  link/         — Pro DJ Link packets: announce, beats, status, position, master handoff
  dbserver/     — Pioneer dbserver protocol (menus, metadata, analysis over TCP), client and server
  nfs/          — NFSv2/UDP client and server, the media transport between players
  rekordbox/    — export.pdb and ANLZ readers (vendored, patched rekordcrate)
  mediaserver/  — Serve a music folder to other decks (dbserver + NFS + background analysis)
  stems/        — OverCue-prepared stems (the CDJMODS USB format)
  stemd/        — A stemd-compatible stem server (stems for CDJ-3000s running cdj3k-mods)
  aes67/        — AES67 network audio out: RTP L24, SAP/SDP, a PTPv2 follower
  plugin/       — OpenDeck as a VST3 / CLAP plugin
  protocol/     — Control events; MCU serial protocol for the RP2350 control surface
  timecode/     — DVS: Serato Control Vinyl / CD decoder and the record-drives-the-deck rules
  db/           — SQLite track library (not yet used by the app)
  ui/           — Shared UI components
  app/          — Main binary: the deck, both screens and faceplates, browser, Link
                  glue, wgpu / SDL / framebuffer output, control surfaces, iOS and Android entry
```

### Graphics

- **wgpu**: Vulkan on Linux and the Pi, Metal on iOS and the Mac, GL where
  that is all there is.
- **SDL2**: for GLES 2 boards and bare KMSDRM.
- **winit**: windows and input.
- **egui**: the screens, keys and panels.
- **WGSL shaders**: the waveforms.

The UI is a **game HUD**, not an application.
- **Playing:** every frame redraws the whole screen, paced by the display's
  frame callback, so the playhead moves in whole display periods and never
  judders. The drawn playhead free-runs at the true playback rate and is
  phase-locked to the audio clock.
- **Paused and untouched:** it idles at 10 fps.

### Audio engine

The audio engine runs on its own real-time thread and talks to the UI through
lock-free atomics.

- **Key lock:** MASTER TEMPO uses the selected key-lock engine across the full
  tempo range. MASTER TEMPO off is plain varispeed.
- **Stops and starts:** a stop fades over 3 ms, so a released CUE never
  clicks. A start has no fade, so CUE lands on the beat.
- **SLIP** keeps a shadow playhead running under loops, held hot cues and
  scratches, and jumps to it when they end.
- **Loading:** a load decodes in the background. Play can start as soon as
  4 s past the cue are ready, and playback waits at the decode frontier if it
  ever catches up. Every track is resampled to the output's rate.

Details: `AUDIO_ENGINE.md` and `docs/design/track-loading.md`.

### Analysis

- **Beat grid:** MiniBPM makes a first tempo guess. Then the tempo and phase
  are fitted together against an onset curve over the whole track, placing
  beats where rekordbox does. Tempo matches rekordbox's exactly on 222 of
  226 test tracks, and grids land a median 1.3 ms from rekordbox's.
- **Key:** a whitened, tuning-corrected chroma, matched against key profiles
  learned from rekordbox-analysed tracks. Keys are named as rekordbox names
  them.
- **Phrases:** intro, verse, chorus and outro, written as rekordbox's PSSI
  section.
- **Waveforms:** built for both screens and for other players in rekordbox's
  formats (blue, RGB, 3-band).

### Protocol compatibility

**Pro DJ Link** is Pioneer's CDJ network protocol, documented by the
[dysentery](https://github.com/Deep-Symmetry/dysentery) project. OpenDeck
implements:
- the announce, beat, status and position packets;
- the SYNC / master handshake;
- the dbserver protocol, both directions;
- the NFS media transport.

So it syncs tempo and phase with real players, hands master back and forth
with them, and exchanges tracks with them.

---

## Philosophy

Pioneer makes good hardware. They also use their market position to maintain a closed ecosystem that extracts money from DJs and venues at every step: expensive hardware, rekordbox subscription, proprietary USB formats, licensing fees for third-party integration.

The open source DJ tooling community (Mixxx, xwax, beat-link, dysentery) has done remarkable work. This project's goal is to turn that knowledge into a complete, deployable hardware product that any DJ can build, any venue can install, and any developer can extend.

The name is deliberately provocative. The CDJ-3000 is not a trademark we are imitating; it is a benchmark we are matching.

---

## Contributing

The codebase is Rust throughout. Contributions are welcome in any area. The
most useful near-term work:

- **A physical CDJ-3000 on the network.** Run the
  [interop kit](docs/testing/cdj-3000-interop.md) and report back.
- **rekordbox data, both ways.** Phrases and colour waveforms from sticks,
  passed through to CDJs, and test sticks that exercise every analysis
  section rekordbox writes.
- **CDJ-3000 parity.** The open items in
  [docs/TODO-cdj-3000.md](docs/TODO-cdj-3000.md): sorting, TRACK FILTER and
  KEY SYNC.
- **An XDJ loading from OpenDeck.** The servers are in; the acceptance test on
  a real XDJ is not (see `docs/reference/prodj-link-media.md`).
- **Hardware.** The panel board is generated and routed
  ([hardware/](hardware/README.md)). It needs its control positions checked
  and a first fab. RP2350 firmware for it is no_std Rust.

**Docs in the same commit.** A change that adds, removes or changes a feature
updates [CHANGELOG.md](CHANGELOG.md), [docs/FEATURES.md](docs/FEATURES.md) and
any sentence in this README it makes false.

### Contributors

Thank you to everyone who has sent work in. The changelog names the
contributor on each change.

- **Marius Dege** ([@degeable](https://github.com/degeable)): MIDI learn
  (`opendeck --midi-learn`) and the controller actions it needed; the
  direction lever (REV, SLIP REV); BEAT JUMP and QUANTIZE values; WAVEFORM
  CURRENT POSITION; beat jumps resolved on the audio side
  (#93–#96, #98).
- **David** ([@mortalinstrument](https://github.com/mortalinstrument)):
  browsing a CDJ-3000 over LINK, loading from a linked player while it
  downloads, the iOS audio session, and CDJ-3000 screen work (#50, #51,
  #53, #54).

---

## License

GPL-2.0-or-later: the full text is in [COPYING](COPYING). If you build a product with this, the product must be open source. That is intentional.

The macOS app has [libusb](https://libusb.info) 1.0.27 built in (LGPL-2.1-or-later; its source is in the [`libusb1-sys`](https://crates.io/crates/libusb1-sys/0.7.0) crate).

Protocol implementations (ProDJ Link, timecode formats) are based on publicly documented reverse-engineered specifications and are not subject to any Pioneer trademark or patent claims we are aware of. If you believe otherwise, open an issue.
