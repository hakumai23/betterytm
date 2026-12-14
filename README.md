# BetterYTM

BitChord-inspired cross-platform YouTube Music & high-fidelity local/WebDAV audio client built with **Flutter** and **Rust** (`flutter_rust_bridge` v2), targeting **iOS (sideload)** and **Linux (Arch Linux / AppImage / tarball)**.

Licensed under **GNU GPL v3.0**.

## Key Features
- **Rust Float32 DSP Engine**: Symphonia (`FLAC`, `ALAC`, `AAC`, `MP3`, `Vorbis`, `WAV`) + bundled `libopus` (`WebM`/`Ogg Opus`), gapless dual-deck playback, equal-power crossfade, 10-band EQ, 16-band spectrum analyzer, and `cpal` output.
- **InnerTube & Multi-Layer PO Token**: Multi-client fallback (`VISIONOS`, `WEB_REMIX`, `TVHTML5_SIMPLY`, `WEB_SAFARI`, `MWEB`), `boa_engine` signature/n-param cipher solver, Google Cookie + `SAPISIDHASH` login via WebView (`WKWebView` on iOS, `webkit2gtk-4.1` on Linux), and external PO Token provider fallback.
- **10-Provider Lyrics & Translation Pipeline**: BiniLyrics, lrc.red, BetterLyrics, LyricsPlus (with mirror failover), SimpMusic, Unison, LRCLIB, KuGou, Megalobiz, Genius, and YouTube Music transcript fallback. Full TTML syllable/word timing, background vocals (`x-bg`), duet alignment, SQLite cache, and `LyricsTranslation` batching (3,500-char PUA delimiters) + optional Gemini/OpenAI backends.
- **Hybrid MV Mode**: Seamless Song <-> Video toggle using `media_kit` (`libmpv`) while preserving playback position.
- **External Addons & Network**: BitChord-compatible `manifest.json` lossless source modules, WebDAV (`PROPFIND`), local folder scanning (`lofty`), offline downloads with embedded artwork/lyrics tags, Spotify playlist import, Last.fm & ListenBrainz scrobbling, Linux MPRIS2 (`zbus`), and Discord Rich Presence.
- **Automix & Listen Together**: Hybrid beat analysis (iOS Core ML Neural Engine bridge / Linux Rust DSP) + WSOLA time-stretching and bass-handover crossover; BitChord `bitchord.v1` WebSocket party sync.

## Building on Arch Linux
```bash
sudo pacman -S gtk3 alsa-lib pipewire webkit2gtk-4.1 mpv opus sqlite cmake clang ninja pkgconf rust
flutter pub get
flutter build linux --release
```
Or package cleanly with `makepkg`:
```bash
cd packaging/arch
makepkg -si
```

## Building & Sideloading on iOS (macOS / GitHub Actions)
GitHub Actions builds `BetterYTM-ios-unsigned.ipa` on `macos-latest`.
Install or update over your existing app (to preserve offline library & SQLite data) using **AltStore**, **SideStore**, **Sideloadly**, or Xcode on macOS:
```bash
rustup target add aarch64-apple-ios
flutter pub get
flutter build ios --release --no-codesign
```
