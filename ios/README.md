# Musicman for iPhone

Open `ios/Musicman.xcodeproj` on an Apple silicon Mac with Xcode, the Metal toolchain and a Rust toolchain managed by rustup. Install both Rust targets first.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
open ios/Musicman.xcodeproj
```

Choose the Musicman scheme and an iPhone running iOS 17 or later. For a physical device, select your development team and an explicit bundle identifier that you own. Enable the MusicKit App Service for that identifier in Apple Developer and use the same identifier in Xcode. Library access requires the listener’s permission. Subscription streaming also requires an eligible, signed-in account. [Apple’s MusicKit setup](https://developer.apple.com/documentation/musickit/using-automatic-token-generation-for-apple-music-api)

The first build downloads a checksum-verified Zed source archive. GPUI’s iOS backend uses UIKit and Metal. The phone shares the desktop Rust queue, curation, commands, EQ settings, color palette and LCD drawing. A separate iOS Cargo lockfile pins the newer GPUI backend. The Xcode project is checked in. Regenerate with `xcodegen generate --spec ios/project.yml` after changing the project spec. [Zed iOS backend](https://github.com/zed-industries/zed/pull/63068) · [Rust iOS targets](https://doc.rust-lang.org/rustc/platform-support/apple-ios.html)

## Using the player

Choose **Apple Music** to load your library or **Import files** to copy audio into the app. Tap a title to play, or its **···** button to queue, keep or hide it. The library feed opens albums with a tap. Open **Search** and type any part of a song, artist or album. Results update as you type and tolerate misspellings and transposed letters. **Next** inserts a result after the current track. **+ Queue** appends it. In **Queue**, drag the ≡ handle to reorder a recording. The library command field still accepts instructions such as `repeat one`. In a nested view, Back and the edge swipe return to the previous page.

**Work** and **Workout** select a collection and change the whole player’s appearance. Both use the same playback queue. Workout ranks recordings using Replay appearances, play counts where available, membership in training and DnB playlists, and artist affinity. The player remembers your mode, queue, position and EQ. After launch, press Play to resume.

In **Player**, the timeline and transport stay within reach while the sleeve and track details scroll. **Signal** shows source and output separately. Apple Music’s active variant is optional. **EQ** processes imported files. MusicKit manages its own audio path. Rate matching requests a supported wired output rate and checks the resulting session rate. [MusicKit active audio variant](https://developer.apple.com/documentation/musickit/musicplayer/state-swift.class/audiovariant)

## Listening history and ratings

The five numbered buttons under **Your rating** in Player save a score for the displayed recording. Tap a different number to change it or **Clear** to remove it. Ratings stay with that recording across Work and Workout.

Musicman keeps a SQLite database in the app’s local storage. A play starts when playback advances. Listening time follows the playing clock across pauses and seeks. The report counts deliberate Next actions as skips and shows how many happened before 30 seconds of listening. Pauses, interruptions, track replacements and technical failures are recorded separately. A paired Mac can retrieve the data from a development build through Xcode’s device connection.

```sh
python3 ios/listening-insights.py --device "Your iPhone" --mode Workout --sort skips
python3 ios/listening-insights.py --device "Your iPhone" --ratings
```

## Personal development builds

Optional settings go in the Git-ignored `ios/Local.xcconfig`. `MUSICMAN_RUST_BIN` and `RUSTUP_HOME` can select an existing Rust installation. `DEVELOPMENT_TEAM` chooses your signing team. `MUSICMAN_SHELF_SEED` can point to a Mac Musicman album-shelves.json. Setting it embeds that private album list in your build and seeds the phone’s local settings on first use. Leave it unset for a distributable build.

## Device acceptance

Start with headphones connected and output at a comfortable level. Import a known lossless file and check its format, depth and sample rate in Signal. Pause, relaunch, and check the restored position. Switch modes while the song plays and verify the queue and position. Try lock-screen controls, a call interruption and disconnecting headphones. Then play a subscription recording and check the actual variant reported by MusicKit. These last checks depend on the account, device and audio route.
