# Backspin

Backspin records your games on Windows and clips your best moments automatically. It keeps the last minutes of your game ready, saves a clip when you press a key, and in eleven games it clips your kills, multi-kills, aces, round wins and highscores by itself. Every fight becomes one clip in your library, named after what happened.

**[Download Backspin](https://backspin-clips.com)** · Windows 10 and 11 · Free

![The Backspin library: a day of clips as tiles, the best fight of the day shown large](docs/media/library.webp)

## Clips that make themselves

You keep playing. Backspin notices the kill, waits until the fight is over and saves the whole fight as one clip, with every moment marked on its timeline. Counter-Strike 2, Dota 2 and League of Legends report their kills to Backspin through their official local interfaces. In VALORANT, THE FINALS, Battlefield 6, Overwatch, Deadlock and Apex Legends, Backspin sees the moment in the recorded picture. KovaaK's and Aim Lab get a clip for every new highscore. You choose per game which moments become clips.

Every other game is recorded too, and <kbd>F8</kbd> saves a clip whenever you want one. Backspin finds most games by itself; one it misses, you add in the settings.

## Recorded the way you saw it

Backspin encodes on your graphics card with the vendor's own encoder: NVENC on NVIDIA, AMF on AMD and oneVPL on Intel, in AV1, HEVC or H.264. The replay buffer can live on your SSD instead of your RAM, so the game keeps its memory. Your game, other apps and your microphone are recorded on separate tracks, so you can mute one later. On a Windows version that cannot capture one app's sound, the game track holds the whole PC's sound instead.

![The quick settings over the library: buffer length, quality and sound one click away](docs/media/quick-settings.webp)

## Trim it to the frame

The Viewer plays a clip with all of its moments next to it. Drag either end of the timeline to cut it; the handles snap to your kills, and the cut is lossless. Tags, favourites and collections with saved filters keep a big library in order, and export presets make a copy that fits Discord or YouTube.

![The Viewer trimming a Counter-Strike 2 clip, its moments marked on the timeline and its tags and collections on the right](docs/media/viewer.webp)

## Show how you did it

Backspin can record your mouse movement and your key presses beside the video. Switch the input overlay on for any clip afterwards, then place and style it.

![The input overlay of a THE FINALS clip: the pressed keys and the mouse trail over the video, with the overlay's look settings beside it](docs/media/input-overlay.webp)

## Old clips move to your own storage

The optional cloud add-on moves clips older than an age you pick to your own S3-compatible bucket (Amazon S3, Backblaze B2, Cloudflare R2, MinIO and others), and the network share add-on moves them to a folder on your NAS. Automatic uploads wait until no game runs, every copy is checked, and a clip in the cloud stays in your library and plays from there.

If you have no storage of your own, Backspin Cloud will keep your clips on storage that we rent. This optional add-on is in a closed test: you need an invitation or a gift for an account, and nobody can buy a plan yet. It comes with the downloads that have "WithCloud" in their name. When your plan ends, your clips stay there for 7 days. We email you before they are deleted.

![The cloud add-on's rules: upload clips older than one week, which kinds, and whether the local copy stays](docs/media/cloud.webp)

## It stays outside your game

Backspin sees your game through the screen capture built into Windows and hears it through the audio capture built into Windows. It injects nothing, sets no hooks and never reads game memory. It never draws over the game; a short sound tells you that a clip is saved. [docs/product.md](docs/product.md) lists everything it does.

- Backspin works without an account. Only the optional Backspin Cloud needs one.
- It has no telemetry and no crash upload. It looks for newer versions of its add-ons only when you click for that.
- Your clips are files on your PC. They go nowhere unless you turn on an add-on that sends them to your own storage or to Backspin Cloud.

## Build from source

You need Windows 10 or 11 (x64), git, [rustup](https://rustup.rs) and Visual Studio 2022 Build Tools with the "Desktop development with C++" workload. `rust-toolchain.toml` pins the toolchain; rustup installs it on the first `cargo` command. Recording needs an NVIDIA, AMD or Intel graphics card with a current driver.

```sh
cargo run -p bsp-app --bin backspin                    # the library and editor
cargo run -p bsp-recorder --bin backspin-recorder      # the recorder in the tray
```

[CONTRIBUTING.md](CONTRIBUTING.md) explains the checks, and [docs/architecture.md](docs/architecture.md) how the parts fit together.

## Contributing

Issues and pull requests are welcome on [GitHub](https://github.com/Crasius/backspin). Every contribution needs the contributor license agreement in [CLA.md](CLA.md). Please report a security problem as [SECURITY.md](SECURITY.md) describes instead of opening a public issue.

## License

Backspin is source available under the [Functional Source License 1.1, Apache 2.0 Future License](LICENSE) (FSL-1.1-ALv2). You may use, change and share it for any purpose except a Competing Use: making it available to others in a commercial product or service that substitutes for Backspin, substitutes for another product or service Northbyte offers with it, or offers substantially similar functionality ([the licence](LICENSE) has the exact terms). Two years after each version is published, that version is also available under the Apache License 2.0.

Copyright 2026 Timon Holzhäuser. Backspin is published by Northbyte, the sole proprietorship of Timon Holzhäuser. The names Backspin and Northbyte and their logos are not licensed for your own products. The game names, the built-in game artwork and the HUD crops the detectors compare against belong to their publishers and are not covered by the license; the third-party software Backspin uses is listed with its licenses in [assets/notices/THIRD-PARTY-NOTICES.txt](assets/notices/THIRD-PARTY-NOTICES.txt) and in the app, under Settings, About. The vendored SDK headers in `crates/*/vendor/` (MIT) the AnalogSense key tables in `crates/bsp-input/` (MIT, `AnalogSense-LICENSE.txt`) and the Inter font in `crates/ui-theme/assets/fonts/` (SIL Open Font License 1.1) stay under their own licenses.
