# Musicman

<img src="assets/Musicman.png" width="112" height="112" align="right" alt="Musicman stereo icon">

Musicman plays your local files and Apple Music library while Music.app is closed. Browse album shelves, queue a soundtrack, or press ⌘K and type `plastikman playlist on shuffle loop`. The signal inspector shows what Musicman can verify about the recording and your output device.

The interface is written in Rust with GPUI, the framework behind Zed. A Swift adapter connects to MusicKit, iTunesLibrary, AVFAudio and Core Audio in the same process.

## iPhone

Search (⌘F on Mac) matches titles, artists and albums as you type. Each result has **Next** and **+ Queue** controls. Drag a recording by its ≡ handle in **Queue** to change the order.

The iPhone development build shares the Rust player with the Mac app. It has a vertical album feed, touch controls and a dedicated player. See [iPhone setup and device testing](ios/README.md).

**Work** opens the dark listening room. **Workout** opens a light player with training rotation, drum-and-bass picks and frequently played recordings. Changing modes keeps the current queue and playback position.

## Build for Mac

Use macOS 14 or later with Rust, Python 3, Xcode and its Metal compiler installed. If Xcode reports a missing Metal toolchain, run `xcodebuild -downloadComponent MetalToolchain`.

```sh
git clone https://github.com/alfviktor/musicman.git
cd musicman
./build.sh
open build/rust/Musicman.app
```

For daily use, move the built Musicman.app into your Applications folder and open it from there. To pin that copy, Control-click its Dock icon and choose **Options → Keep in Dock**.

The build uses ad hoc signing by default. For personal library access, supply a local Apple Development identity through `SIGN_IDENTITY`. To reuse the certificate in this checkout, run `git config --local musicman.signingIdentity "Apple Development: …"`. Allow media-library access when macOS asks. Apple Music subscription tracks also require a signed-in subscription with access to the recording. Compatibility has been exercised on an Apple silicon Mac.

## Playback

Select a collection or album to see its tracks. Double-click a track to play it. Select one or more tracks for **Play next** or **Add to queue**. The repeat control cycles through off, one song and the entire queue. **Shuffle + loop** shuffles the visible tracks and repeats the queue. **Manage library** also exposes hidden tracks and playlists. Curation edits belong to Musicman and can be reversed.

Musicman opens silently with the last queue, repeat mode, and track position ready. Press Play or Space to resume. Selecting a track explicitly starts it from the beginning. Files opened with ⌘O remain in Opened files on the next launch.

Use ⌘K to search or enter a command. Examples include `night drive playlist on shuffle loop`, `play next Time by Hans Zimmer`, `repeat one`, and `show queue`. Commands are matched locally. Use the arrow keys and Return to choose among matching recordings. Use ⌘O to open audio files and ⌘I to inspect the signal.

Missing files and unavailable recordings are skipped automatically. A looping queue stops quietly when every remaining recording has been tried. Selecting a recording again retries it. Closing the last window or choosing Quit Musicman stops the player.

## Now Playing and equalizer

Click the cover, song title or **Now playing** in the sidebar to see the record sleeve, signal details and upcoming songs. ⌘J toggles this view. Click the timeline to seek. The title bar links back to the collection and album.

**EQ** (⌘E) has three bands and starts off. **Focus** uses a −3 dB high shelf centered at 1 kHz. Editing a band saves a Custom preset. Use ⌘K and enter `save eq late night` to keep a named preset or `eq late night` to recall it. Presets and the last selection persist across launches. Positive gains reserve headroom automatically. The EQ processes local audio files. The MusicKit subscription player offers no public insert for this filter and its stream bypass is shown in the panel.

## Audio quality

Local files play through AVFAudio. Musicman reads the source codec, bit depth when available, and sample rate from the file. Subscription tracks play through MusicKit’s application player with Music.app closed. **Signal** shows the downloaded rendition when identifiable, the active variant when MusicKit reports one, and the hardware output rate. MusicKit can omit the active variant. In that case the stream’s current fidelity is unknown. A download badge describes the stored copy.

Rate matching is opt-in per launch and applies on the next track with a known rate. It can change a supported wired output’s nominal rate, which is shared by other apps. The hardware may mute briefly. Core Audio and the output device determine the final signal path.

## Library data

Musicman reads the local Music library and its Replay playlists. It caches artwork and its searchable index in the user's Library/Caches directory. Curated shelves, hidden items and queue state live in Application Support. Existing installations retain the original Pocketwheel storage paths and bundle identifier for continuity. Personal library records and artwork stay outside the source tree.

Personal Workout shelves can combine albums and individual recordings. In `workout-curation.json`, each entry in `shelves` has a `name`, an `albums` list of album artist and title pairs, and a `tracks` list of local recording IDs. Set `primaryShelf` to the name of the shelf that the Workout track list and home shuffle should use. The focused home feed shows the configured shelves. Set `omitPlaylists` to browse these shelves and use commands such as `metrik on shuffle loop`. Set `excludeRap` to filter rap genres and list any additional crossover recordings in `rapRecordings`. Apple Music assigns recording IDs separately on each device.

## Development

`src/` contains the GPUI interface, command handling, curation and queue. `native/` contains the Apple framework adapter. Run `cargo fmt --check` and `cargo test --release --locked` to check the Rust code. The bundled executable accepts `--check --refresh` to re-index the library and check artwork without playback. Add `--prepare "Song title"` to prepare a matching subscription track silently, optionally with `--at 60` to check the restored position.

Musicman is licensed under Apache-2.0. See LICENSE-APACHE and NOTICE. Its native interface borrows the brushed keys and inset displays of vintage stereo components and the compact playlist layout of classic desktop players.
