import AVFoundation
import ImageIO
import MediaPlayer
import MusicKit
import UIKit
import UniformTypeIdentifiers

@_cdecl("pw_library_cache_is_stale") func libraryCacheIsStale() -> Bool {
    guard MusicAuthorization.currentStatus == .authorized else { return false }
    if ProcessInfo.processInfo.arguments.contains("--refresh") { return true }
    guard let indexed = try? Library.cache.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate else { return false }
    return MPMediaLibrary.default().lastModifiedDate > indexed
}

/// UIKit owns keyboard composition and selection. GPUI places the field and renders the matches.
@MainActor private final class LibrarySearchField: NSObject, UITextFieldDelegate {
    static let shared = LibrarySearchField()
    private var field: UITextField?

    func hide() {
        guard let field else { return }
        self.field = nil
        field.resignFirstResponder()
        field.removeFromSuperview()
    }

    func place(_ frame: CGRect, workout: Bool, initial: UnsafePointer<CChar>) {
        if let field {
            if field.frame != frame { field.frame = frame }
            return
        }
        guard let window = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
            .first(where: { $0.activationState == .foregroundActive })?.keyWindow else { return }
        let input = UITextField(frame: frame)
        input.text = String(cString: initial)
        input.font = .monospacedSystemFont(ofSize: 17, weight: .regular)
        input.overrideUserInterfaceStyle = workout ? .light : .dark
        input.textColor = workout ? UIColor(red:0.094,green:0.329,blue:0.275,alpha:1)
                                  : UIColor(red:0.569,green:0.843,blue:0.953,alpha:1)
        input.tintColor = input.textColor
        input.placeholder = "Song, artist or album…"
        input.accessibilityIdentifier = "library-search-field"
        input.accessibilityLabel = "Search your music library"
        input.clearButtonMode = .whileEditing
        input.autocorrectionType = .no
        input.spellCheckingType = .no
        input.autocapitalizationType = .none
        input.smartQuotesType = .no
        input.smartDashesType = .no
        input.returnKeyType = .search
        input.delegate = self
        input.addTarget(self, action: #selector(queryChanged(_:)), for: .editingChanged)
        window.addSubview(input)
        field = input
        input.becomeFirstResponder()
    }
    @objc private func queryChanged(_ sender: UITextField) {
        emit(Engine.shared.sink, "searchText", ["query": sender.text ?? ""])
    }
    func textFieldShouldReturn(_ field: UITextField) -> Bool {
        field.resignFirstResponder()
        return false
    }
}

@_cdecl("pw_library_search_field") public func pwLibrarySearchField(_ x: Float, _ y: Float, _ width: Float, _ height: Float,
                                                                     _ workout: Bool, _ text: UnsafePointer<CChar>?) {
    MainActor.assumeIsolated {
        if let text {
            LibrarySearchField.shared.place(CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(width), height: CGFloat(height)),
                                             workout: workout, initial: text)
        } else {
            LibrarySearchField.shared.hide()
        }
    }
}

extension Library {
    static func read() throws -> Self {
        guard MusicAuthorization.currentStatus == .authorized else {
            return Library(tracks: [], playlists: [])
        }
        let tracks = (MPMediaQuery.songs().items ?? []).map { item in
            Track(id: String(format: "%016llX", item.persistentID), title: item.title ?? "",
                  artist: item.artist ?? "", album: item.albumTitle ?? "",
                  albumArtist: item.albumArtist ?? item.artist ?? "", disc: item.discNumber,
                  number: item.albumTrackNumber, seconds: item.playbackDuration, file: nil, genre: item.genre, year: item.releaseDate.map { Calendar.current.component(.year, from: $0) }, playCount: item.playCount)
        }
        let mixes = (MPMediaQuery.playlists().collections ?? []).compactMap { collection -> Mix? in
            guard let playlist = collection as? MPMediaPlaylist else { return nil }
            return Mix(name: playlist.name ?? "Playlist", ids: playlist.items.map { String(format: "%016llX", $0.persistentID) },
                       persistentKey: String(format: "%016llX", playlist.persistentID))
        }
        return Library(tracks: tracks, playlists: mixes)
    }
}

actor Artwork {
    static let shared = Artwork()
    func load(ids: [String], sink: EventSink?) throws {
        let directory = Library.cache.deletingLastPathComponent().appendingPathComponent("covers-v1")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        for id in Set(ids) {
            guard id.count == 16, let value = UInt64(id, radix: 16),
                  MusicAuthorization.currentStatus == .authorized else { continue }
            let target = directory.appendingPathComponent(id + ".jpg")
            if !FileManager.default.fileExists(atPath: target.path) {
                let predicate = MPMediaPropertyPredicate(value: NSNumber(value: value), forProperty: MPMediaItemPropertyPersistentID)
                guard let cover = MPMediaQuery(filterPredicates: [predicate]).items?.first?.artwork,
                      let data = cover.image(at: CGSize(width: 480, height: 480))?.jpegData(compressionQuality: 0.88) else { continue }
                try data.write(to: target, options: .atomic)
            }
            emit(sink, "cover", ["id": id])
        }
    }
}

@MainActor final class MobileLibrary: NSObject, UIDocumentPickerDelegate {
    static let shared = MobileLibrary()
    private var sink: EventSink?
    nonisolated private static let directory = URL.applicationSupportDirectory.appendingPathComponent("Imports", isDirectory: true)
    static func fileURL(for track: Track) -> URL? {
        guard let path = track.file?.path, path.hasPrefix("/Imports/") else { return track.file }
        return URL.applicationSupportDirectory.appendingPathComponent(String(path.dropFirst()))
    }
    private func sheetHost() throws -> UIViewController {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first(where: { $0.activationState == .foregroundActive })?.keyWindow,
              let host = window.rootViewController, host.presentedViewController == nil else {
            throw PlayerError("Close the current sheet and try again.")
        }
        return host
    }

    struct QueryPrompt: Decodable {
        let query: String
        let workout: Bool
    }

    func prompt(_ request: QueryPrompt, sink: EventSink?) throws {
        let host = try sheetHost()
        let sheet = UIAlertController(title: "Find music or run a command", message: nil, preferredStyle: .alert)
        sheet.overrideUserInterfaceStyle = request.workout ? .light : .dark
        sheet.addTextField { field in
            field.text = request.query
            field.placeholder = "Artist, song, or command"
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
            field.clearButtonMode = .whileEditing
            field.returnKeyType = .search
        }
        for (title, run) in [("Find", false), ("Run command", true)] {
            let action = UIAlertAction(title: title, style: .default) { [weak sheet] _ in
                let query = sheet?.textFields?.first?.text ?? ""
                emit(sink, "phoneQuery", ["query": query, "run": run])
            }
            sheet.addAction(action)
            if !run { sheet.preferredAction = action }
        }
        sheet.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        host.present(sheet, animated: true)
    }

    func pick(sink: EventSink?) throws {
        let host = try sheetHost()
        self.sink = sink
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.audio], asCopy: true)
        picker.delegate = self
        picker.allowsMultipleSelection = true
        host.present(picker, animated: true)
    }
    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        let callback = sink
        Task.detached {
            var tracks = [Track]()
            do {
                for url in urls {
                    let folder = UUID().uuidString
                    let dest = Self.directory.appendingPathComponent(folder, isDirectory: true)
                    try FileManager.default.createDirectory(at: dest, withIntermediateDirectories: true)
                    try FileManager.default.copyItem(at: url, to: dest.appendingPathComponent(url.lastPathComponent))
                    let stable = URL(fileURLWithPath: "/Imports").appendingPathComponent(folder).appendingPathComponent(url.lastPathComponent)
                    let source = dest.appendingPathComponent(url.lastPathComponent)
                    let asset = AVURLAsset(url: source)
                    let metadata = (try? await asset.load(.commonMetadata)) ?? []
                    func field(_ key: AVMetadataKey) async -> String? {
                        guard let item = AVMetadataItem.metadataItems(from: metadata, withKey: key, keySpace: .common).first else { return nil }
                        return try? await item.load(.stringValue)
                    }
                    let title = await field(.commonKeyTitle) ?? url.deletingPathExtension().lastPathComponent
                    let artist = await field(.commonKeyArtist) ?? ""
                    let album = await field(.commonKeyAlbumName) ?? ""
                    let seconds = (try? await asset.load(.duration).seconds) ?? 0
                    if let item = AVMetadataItem.metadataItems(from: metadata, withKey: AVMetadataKey.commonKeyArtwork, keySpace: .common).first,
                       let bytes = try? await item.load(.dataValue),
                       let image = CGImageSourceCreateWithData(bytes as CFData,nil),
                       let thumb = CGImageSourceCreateThumbnailAtIndex(image,0,[kCGImageSourceCreateThumbnailFromImageAlways:true,kCGImageSourceThumbnailMaxPixelSize:800] as CFDictionary),
                       let jpeg = UIImage(cgImage: thumb).jpegData(compressionQuality: 0.9) {
                        let covers = Library.cache.deletingLastPathComponent().appendingPathComponent("covers-v1")
                        try? FileManager.default.createDirectory(at: covers, withIntermediateDirectories: true)
                        try? jpeg.write(to: covers.appendingPathComponent(folder + ".jpg"), options: .atomic)
                    }
                    tracks.append(Track(id: stable.absoluteString, title: title, artist: artist, album: album, albumArtist: artist,
                                        disc: 0, number: 0, seconds: seconds.isFinite ? seconds : 0, file: stable))
                }
            } catch { emit(callback, "error", ["action":"open", "message":error.localizedDescription]) }
            if !tracks.isEmpty, let data = try? JSONEncoder().encode(tracks),
               let list = try? JSONSerialization.jsonObject(with: data) { emit(callback, "files", ["tracks": list]) }
        }
    }
}

struct OutputDevice {
    let uid: String
    let summary: String
    let rate: Double
    let canMatch: Bool
    static func current() -> Self? {
        let session = AVAudioSession.sharedInstance()
        guard let port = session.currentRoute.outputs.first else { return nil }
        return Self(uid: port.uid, summary: "\(port.portName) · \(AudioQuality.rate(session.sampleRate))",
                    rate: session.sampleRate, canMatch: [.headphones, .usbAudio].contains(port.portType))
    }
}

@MainActor final class RateMatcher {
    private var original: (uid: String, preference: Double, last: Double)?
    func apply(_ device: OutputDevice, hz: Double) async throws {
        guard device.canMatch, OutputDevice.current()?.uid == device.uid else { throw PlayerError("Output changed.") }
        let session = AVAudioSession.sharedInstance()
        let baseline = original.flatMap { $0.uid == device.uid && abs($0.last-device.rate) < 1 ? $0.preference : nil } ?? session.preferredSampleRate
        try session.setPreferredSampleRate(hz)
        guard let current = OutputDevice.current(), current.uid == device.uid, abs(current.rate-hz) < 1 else {
            if OutputDevice.current()?.uid == device.uid { try? session.setPreferredSampleRate(baseline) }
            throw PlayerError("This output did not accept the source rate.")
        }
        original = (device.uid, baseline, hz)
    }
    func restore(wait: Bool) {
        defer { original = nil }
        guard let original, let current = OutputDevice.current(), original.uid == current.uid,
              abs(original.last-current.rate) < 1 else { return }
        try? AVAudioSession.sharedInstance().setPreferredSampleRate(original.preference)
    }
}

// MusicKit can acknowledge Play while its clock is still paused or buffering.
struct MusicKitStartup {
    private var lastPlayingTime: TimeInterval?

    mutating func advanced(_ status: MusicKit.MusicPlayer.PlaybackStatus, at time: TimeInterval) -> Bool {
        guard status == .playing, time.isFinite, time >= 0 else {
            lastPlayingTime = nil
            return false
        }
        defer { lastPlayingTime = time }
        return lastPlayingTime.map { time > $0 } ?? false
    }
}

@MainActor final class MobileSession: NSObject {
    static let shared = MobileSession()
    private(set) var epoch = 0
    private var ownsFileSession = false

    func activateForFile() throws {
        let audio = AVAudioSession.sharedInstance()
        if audio.category != .playback || audio.mode != .default {
            try audio.setCategory(.playback, mode: .default)
        }
        try audio.setActive(true)
        ownsFileSession = true
    }

    func releaseFileSession() {
        guard ownsFileSession else { return }
        ownsFileSession = false
        try? AVAudioSession.sharedInstance().setActive(false)
    }

    func observe() {
        // A private development build can carry album names across device-specific library IDs.
        if let seed = Bundle.main.url(forResource: "album-shelves", withExtension: "json") {
            let folder = URL.applicationSupportDirectory.appendingPathComponent("Pocketwheel")
            let destination = folder.appendingPathComponent("album-shelves.json")
            if !FileManager.default.fileExists(atPath: destination.path) {
                try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try? FileManager.default.copyItem(at: seed, to: destination)
            }
        }
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(route(_:)), name: AVAudioSession.routeChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(interrupted(_:)), name: AVAudioSession.interruptionNotification, object: nil)
        center.addObserver(self, selector: #selector(checkpoint), name: UIApplication.didEnterBackgroundNotification, object: nil)
    }
    @objc private func route(_ note: Notification) {
        let disconnected = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? NSNumber)?.uintValue == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
        Task { @MainActor in
            if disconnected { self.pause() } else { Engine.shared.info() }
        }
    }
    @objc private func interrupted(_ note: Notification) {
        guard (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? NSNumber)?.uintValue == AVAudioSession.InterruptionType.began.rawValue else { return }
        // This notification belongs to our AVAudioSession. MusicKit manages the
        // library player's interruptions, including the handoff from a local file.
        Task { @MainActor in
            guard self.ownsFileSession else { return }
            self.ownsFileSession = false
            self.pause()
        }
    }
    private func pause() {
        epoch += 1
        let engine = Engine.shared
        ListeningHistory.shared.interrupted()
        engine.local?.pause()
        engine.filtered?.pause()
        if engine.kitActive { engine.player.pause() }
        engine.playing = false
        engine.matchedDevice = nil
        engine.matcher.restore(wait: false)
        engine.info()
    }
    @objc private func checkpoint() { Engine.shared.info(); ListeningHistory.shared.checkpoint(); emit(Engine.shared.sink, "checkpoint") }
}

// MusicKit owns its system controls. Imported files use the same Rust queue as the touch UI.
@MainActor final class MobileRemote {
    static let shared = MobileRemote()
    private var handlers: [(MPRemoteCommand, Any)] = []
    private var metadata: [String: Any] = [:]
    private var lastPlaying: Bool?
    private var anchor = 0.0
    private var anchorTime = Date.distantPast

    func claim(_ track: Track) {
        release()
        metadata = [MPMediaItemPropertyTitle: track.title, MPMediaItemPropertyArtist: track.artist, MPMediaItemPropertyAlbumTitle: track.album]
        if let folder = track.file?.deletingLastPathComponent().lastPathComponent, UUID(uuidString: folder) != nil {
            let url = Library.cache.deletingLastPathComponent().appendingPathComponent("covers-v1/\(folder).jpg")
            if let image = UIImage(contentsOfFile: url.path) {
                metadata[MPMediaItemPropertyArtwork] = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
            }
        }
        let center = MPRemoteCommandCenter.shared()
        for (command, name) in [(center.playCommand, "play"), (center.pauseCommand, "pause"),
                                (center.togglePlayPauseCommand, "toggle"), (center.nextTrackCommand, "next"),
                                (center.previousTrackCommand, "previous")] {
            let token = command.addTarget { _ in
                Task { @MainActor in
                    let engine = Engine.shared
                    guard engine.id == track.id, engine.fileURL != nil, !engine.transitioning else { return }
                    if name == "next" || name == "previous" { emit(engine.sink, "remote", ["action": name]); return }
                    if (name == "play" && engine.playing) || (name == "pause" && !engine.playing) { return }
                    do { try await engine.command("toggle", Data()) }
                    catch { emit(engine.sink,"error",["action":"toggle","message":error.localizedDescription]) }
                }
                return .success
            }
            handlers.append((command, token))
        }
    }
    func update(playing: Bool, position: Double, duration: Double) {
        guard !handlers.isEmpty else { return }
        let expected = anchor + ((lastPlaying ?? false) ? Date().timeIntervalSince(anchorTime) : 0)
        guard lastPlaying != playing || abs(expected - position) > 1.5 else { return }
        lastPlaying = playing
        anchor = position
        anchorTime = Date()
        metadata[MPNowPlayingInfoPropertyElapsedPlaybackTime] = position
        metadata[MPMediaItemPropertyPlaybackDuration] = duration
        metadata[MPNowPlayingInfoPropertyPlaybackRate] = playing ? 1.0 : 0.0
        MPNowPlayingInfoCenter.default().nowPlayingInfo = metadata
    }
    func release() {
        guard !handlers.isEmpty else { return }
        for (command, token) in handlers {command.removeTarget(token)}
        handlers.removeAll()
        metadata.removeAll()
        lastPlaying = nil
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }
}
