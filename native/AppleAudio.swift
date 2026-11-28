#if os(macOS)
import AppKit
import iTunesLibrary
#else
import UIKit
#endif
import AVFAudio
import AVFoundation
import AudioToolbox
import MediaPlayer
import MusicKit
import ImageIO
import UniformTypeIdentifiers

struct PlayerError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

// Only failures belonging to one recording can advance the queue. Route,
// authorization and connection failures must be handled by the listener.
struct UnavailableTrack: LocalizedError {
    let reason: String
    init(_ reason: String) { self.reason = reason }
    var errorDescription: String? { reason }

    static func matches(_ error: Error) -> Bool {
        if error is UnavailableTrack { return true }
        var cause: NSError? = error as NSError
        for _ in 0..<6 {
            guard let e = cause else { break }
            if e.domain == MPErrorDomain {
                if e.code == MPError.Code.notFound.rawValue {return true}
                if [MPError.Code.permissionDenied, .cloudServiceCapabilityMissing, .networkConnectionFailed, .requestTimedOut,
                    .cancelled].contains(where: { $0.rawValue == e.code }) {return false}
            }
            if e.domain == NSOSStatusErrorDomain && [kAudioFileInvalidFileError,kAudioFileFileNotFoundError,
                kAudioFileUnsupportedFileTypeError,kAudioFileUnsupportedDataFormatError].contains(where: {Int($0) == e.code}) {return true}
            if e.domain == NSCocoaErrorDomain && [NSFileReadNoSuchFileError, NSFileNoSuchFileError].contains(e.code) { return true }
            if e.domain == AVFoundationErrorDomain && [
                AVError.Code.fileFormatNotRecognized, .fileFailedToParse, .decoderNotFound, .incompatibleAsset, .invalidSourceMedia, .noLongerPlayable
            ].contains(where: { $0.rawValue == e.code }) { return true }
            // Some MusicKit builds wrap catalog failures in an opaque player error.
            let detail = [e.localizedDescription, e.localizedFailureReason ?? "",
                          e.userInfo[NSDebugDescriptionErrorKey] as? String ?? ""].joined(separator: " ").lowercased()
            if ["no playable items", "no playable content", "item is not playable", "track is unavailable",
                "not available in your country or region"].contains(where: detail.contains) { return true }
            cause = e.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return false
    }
}

typealias EventSink = @convention(c) (UnsafePointer<CChar>) -> Void
func emit(_ sink: EventSink?, _ kind: String, _ data: [String: Any] = [:]) {
    var event = data
    event["kind"] = kind
    if let bytes = try? JSONSerialization.data(withJSONObject: event) {
        String(decoding:bytes,as:UTF8.self).withCString { sink?($0) }
    }
}

#if os(macOS)
private actor Artwork {
    static let shared = Artwork()
    static let directory = Library.cache.deletingLastPathComponent().appendingPathComponent("covers-v1")
    func load(ids: [String], sink: EventSink?) throws {
        let fm = FileManager.default
        try fm.createDirectory(at:Self.directory,withIntermediateDirectories:true)
        var pending = Set(ids.filter { $0.count == 16 && $0.allSatisfy(\.isHexDigit) && !fm.fileExists(atPath:Self.directory.appendingPathComponent($0+".jpg").path) })
        guard !pending.isEmpty else { return }
        let library = try ITLibrary(apiVersion:"1.0")
        for item in library.allMediaItems {
            let id = String(format:"%016llX",item.persistentID.uint64Value)
            guard pending.remove(id) != nil else { continue }
            autoreleasepool {
                guard let data = item.artwork?.imageData, let source = CGImageSourceCreateWithData(data as CFData,nil),
                      let thumb = CGImageSourceCreateThumbnailAtIndex(source,0,[kCGImageSourceCreateThumbnailFromImageAlways:true,kCGImageSourceThumbnailMaxPixelSize:520,kCGImageSourceCreateThumbnailWithTransform:true] as CFDictionary) else { return }
                let output = NSMutableData()
                guard let dest = CGImageDestinationCreateWithData(output,UTType.jpeg.identifier as CFString,1,nil) else { return }
                CGImageDestinationAddImage(dest,thumb,[kCGImageDestinationLossyCompressionQuality:0.88] as CFDictionary)
                if CGImageDestinationFinalize(dest), (try? (output as Data).write(to:Self.directory.appendingPathComponent(id+".jpg"),options:.atomic)) != nil { emit(sink,"cover",["id":id]) }
            }
            if pending.isEmpty { break }
        }
    }
}

#endif

@MainActor final class Engine: NSObject, AVAudioPlayerDelegate {
    static let shared = Engine()
    var sink: EventSink?
    var local: AVAudioPlayer?
    var filtered: EqualizedFile?
    var fileURL: URL?
    var gains = EqualizerGains(low: 0, mid: 0, high: 0)
    var kitActive = false
    var player: ApplicationMusicPlayer { .shared }
    var id = "", source = "", playing = false
    var sourceRate: Double?
    var timer: Timer?
    var generation = 0
    var transitioning = false
    var matchedDevice: String?
    let matcher = RateMatcher()
    var songs: [String: Song] = [:]
    var position: Double { filtered?.position ?? local?.currentTime ?? (kitActive ? player.playbackTime : 0) }
    var streamDuration: Double = 0
    var duration: Double { filtered?.duration ?? local?.duration ?? (kitActive ? streamDuration : 0) }
    func info(_ kind: String = "state") {
        #if os(iOS)
        ListeningHistory.shared.sample(position: position, playing: playing, duration: duration)
        MobileRemote.shared.update(playing: playing, position: filtered?.position ?? local?.currentTime ?? 0,
                                   duration: filtered?.duration ?? local?.duration ?? 0)
        #endif
        let device = OutputDevice.current()
        let variant = kitActive ? player.state.audioVariant?.description : nil
        emit(sink,kind,["id":id,"playing":playing,"source":source,"active":variant ?? (kitActive ? "Unreported by MusicKit" : ""),
                        "output":device?.summary ?? "Output unavailable","matching":matchedDevice != nil,"canMatch":device?.canMatch ?? false,
                        "eqRoute":kitActive ? "MusicKit bypass" : filtered != nil ? "Active on local file" : "Bypassed",
                        "position":position,
                        "duration":duration])
    }
    func stop(historyReason: String = "closed") {
        #if os(iOS)
        ListeningHistory.shared.finish(historyReason, position: position)
        MobileRemote.shared.release()
        #endif
        timer?.invalidate(); timer = nil
        filtered?.stop(); filtered = nil; fileURL = nil
        local?.stop(); local = nil
        if kitActive { player.stop(); kitActive = false }
        playing = false
    }
    func play(_ track: Track, prepareOnly: Bool, startAt: Double, mode: String = "Work", transition: String = "replaced") async throws {
        guard !transitioning else { throw PlayerError("Playback is already loading.") }
        transitioning = true; defer { transitioning = false }
        generation += 1
        stop(historyReason: transition); streamDuration = track.seconds; id = track.id; source = ""; sourceRate = nil
        #if os(iOS)
        let routeEpoch = MobileSession.shared.epoch
        let fileURL = MobileLibrary.fileURL(for: track)
        #else
        let fileURL = track.file
        #endif
        if let file = fileURL {
            do { _ = try file.resourceValues(forKeys: [.isRegularFileKey]) }
            catch { if UnavailableTrack.matches(error) { throw UnavailableTrack("Audio file is missing.") }; throw error }
            let q = AudioQuality.file(file); source = q.label; sourceRate = q.hz
            if !prepareOnly {
                #if os(iOS)
                try MobileSession.shared.activateForFile()
                #endif
                try await match()
            }
            #if os(iOS)
            guard prepareOnly || routeEpoch == MobileSession.shared.epoch else { throw PlayerError("Output changed. Press Play to resume.") }
            #endif
            try openFile(file, gains: gains, position: startAt, audible: !prepareOnly)

        } else {
            #if os(iOS)
            MobileSession.shared.releaseFileSession()
            #endif
            let authorization = prepareOnly ? MusicAuthorization.currentStatus : await MusicAuthorization.request()
            guard authorization == .authorized else {
                #if os(iOS)
                throw PlayerError("Allow Media & Apple Music access in Settings to play library songs.")
                #else
                throw PlayerError("Allow Music access in System Settings → Privacy & Security → Media & Apple Music.")
                #endif
            }
            let song: Song
            if let cached = songs[track.id] { song = cached } else {
                song = try await SongResolver.resolve(track)
                if songs.count >= 64 {songs.removeAll(keepingCapacity:true)}
                songs[track.id] = song
            }
            #if os(iOS)
            source = "Apple Music"
            #else
            if let url = track.package, let q = AudioQuality.download(url) { source = "Download · " + q.label; sourceRate = q.hz }
            else { source = "Apple Music stream" }
            #endif
            streamDuration = song.duration ?? track.seconds
            player.queue = [song]; kitActive = true
            #if os(macOS)
            if prepareOnly && ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26 {
                if #available(macOS 26.4, *) { player.queue.affectsListeningHistory = false }
            }
            #endif
            if prepareOnly || startAt > 0 {try await player.prepareToPlay()}
            if startAt > 0 {player.playbackTime = min(startAt,song.duration ?? startAt)}
            if !prepareOnly {
                try await match()
                #if os(iOS)
                guard routeEpoch == MobileSession.shared.epoch else { throw PlayerError("Output changed. Press Play to resume.") }
                #endif
                #if os(iOS)
                try await startMusicKit(on: routeEpoch)
                #else
                try await player.play()
                #endif
            }
        }
        if prepareOnly { info("prepared"); stop(); return }
        playing = true
        #if os(iOS)
        ListeningHistory.shared.start(track, mode: mode, position: position, duration: duration)
        if !kitActive { MobileRemote.shared.claim(track) }
        #endif
        info("started")
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats:true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, !self.transitioning else { return }
                if self.kitActive {
                    let status = self.player.state.playbackStatus
                    if status == .stopped { self.finish(); return }
                    self.playing = status == .playing
                }
                self.info()
            }
        }
    }
    #if os(iOS)
    private func startMusicKit(on epoch: Int) async throws {
        try await player.play()
        // The play request can return before the playback state changes.
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: .seconds(12))
        var startup = MusicKitStartup()
        while true {
            guard epoch == MobileSession.shared.epoch else {
                player.pause()
                throw PlayerError("Output changed. Press Play to resume.")
            }
            if startup.advanced(player.state.playbackStatus, at: player.playbackTime) {
                return
            }
            guard clock.now < deadline else {
                player.pause()
                throw PlayerError("Apple Music stayed paused. Tap Play to retry.")
            }
            try await Task.sleep(for: .milliseconds(100))
        }
    }
    #endif

    func openFile(_ url: URL, gains: EqualizerGains, position: Double, audible: Bool) throws {
        // Build the replacement first so a decoder or graph error preserves the existing player.
        let previousLocal = local, previousEQ = filtered
        if gains.flat {
            let next = try AVAudioPlayer(contentsOf: url)
            guard next.prepareToPlay() else { throw UnavailableTrack("The file could not be prepared.") }
            next.currentTime = min(position,next.duration)
            previousEQ?.pause()
            if audible && !next.play() {
                if let previousEQ { try previousEQ.resume() }
                throw PlayerError("Audio output could not start.")
            }
            next.delegate = self
            local = next; filtered = nil
        } else {
            let next = try EqualizedFile(url: url, gains: gains)
            next.seek(position)
            next.onEnd = { [weak self, weak next] in
                guard let self, let next, next === self.filtered else { return }
                self.finish()
            }
            previousLocal?.pause()
            do { if audible { try next.resume() } }
            catch { if audible { _ = previousLocal?.play() }; throw error }
            filtered = next; local = nil
        }
        previousEQ?.stop(); previousLocal?.stop()
        fileURL = url
    }
    func setEQ(_ next: EqualizerGains) throws {
        guard [next.low,next.mid,next.high].allSatisfy({ $0.isFinite && abs($0) <= 6 }) else {
            throw PlayerError("Equalizer bands must be between −6 and +6 dB.")
        }
        if let url = fileURL, next != gains {
            if let filtered, !next.flat { next.apply(to: filtered.equalizer) }
            else { try openFile(url, gains: next, position: filtered?.position ?? local?.currentTime ?? 0, audible: playing) }
        }
        gains = next
        info()
    }
    func match() async throws {
        guard let uid = matchedDevice else {return}
        guard let device = OutputDevice.current(), device.uid == uid else { matchedDevice = nil; throw PlayerError("The selected headphone output changed. Playback was stopped.") }
        if let hz = sourceRate, abs(device.rate-hz)>1 {try await matcher.apply(device,hz:hz)}
    }
    func finish() {
        #if os(iOS)
        ListeningHistory.shared.finish(kitActive ? "kitStopped" : "completed", position: position)
        #endif
        timer?.invalidate(); timer = nil; playing = false; info("ended")
    }
    nonisolated func audioPlayerDidFinishPlaying(_ player:AVAudioPlayer,successfully flag:Bool) {
        Task { @MainActor in guard player === self.local else {return}; if flag {self.finish()} else {self.decodeFailed(player)} }
    }
    private func decodeFailed(_ player: AVAudioPlayer) {
        guard player === local else { return }
        stop(historyReason: "unavailable")
        emit(sink, "unavailable", ["id":id])
    }
    nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: Error?) {
        Task { @MainActor in self.decodeFailed(player) }
    }
    #if os(iOS)
    private var lastTransport: Task<Void, Error>?
    #endif
    func command(_ method: String, _ bytes: Data) async throws {
        #if os(iOS)
        // A row tap during a resume must still get its own completion in Rust.
        if ["play", "prepare", "toggle", "seek"].contains(method) {
            let previous = lastTransport
            let next = Task {
                _ = await previous?.result
                try await perform(method, bytes)
            }
            lastTransport = next
            try await next.value
            return
        }
        #endif
        try await perform(method, bytes)
    }

    private func perform(_ method: String, _ bytes: Data) async throws {
        switch method {
        case "play","prepare":
            struct Start: Decodable { let startAt: Double?; let mode: String?; let transition: String? }
            do {
                let decoder = JSONDecoder()
                let track = try decoder.decode(Track.self,from:bytes)
                let start = try decoder.decode(Start.self,from:bytes)
                try await play(track,prepareOnly:method=="prepare",startAt:max(0,start.startAt ?? 0),
                               mode: start.mode == "Workout" ? "Workout" : "Work", transition: start.transition == "skipped" ? "skipped" : "replaced")
            } catch {stop(historyReason: "error"); info(); throw error}
        case "toggle":
            guard !transitioning else { return }
            #if os(iOS)
            if fileURL != nil && !playing { try MobileSession.shared.activateForFile() }
            #endif
            if let filtered {
                if playing { filtered.pause() } else { try filtered.resume() }
                playing.toggle()
            } else if let local {if local.isPlaying {local.pause()} else {guard local.play() else {throw PlayerError("Could not resume file.")}}; playing = local.isPlaying}
            else if kitActive {
                if player.state.playbackStatus == .playing {
                    player.pause()
                    playing = false
                } else {
                    transitioning = true
                    defer { transitioning = false }
                    #if os(iOS)
                    try await startMusicKit(on: MobileSession.shared.epoch)
                    #else
                    try await player.play()
                    #endif
                    playing = true
                }
            }
            info()
        case "seek":
            guard !transitioning else { return }
            let t = try JSONDecoder().decode(Double.self,from:bytes)
            #if os(iOS)
            ListeningHistory.shared.sample(position: position, playing: playing, duration: duration)
            #endif
            if let filtered { filtered.seek(t); if playing {try filtered.resume()} }
            else if let local { local.currentTime = max(0,min(t,local.duration)) }
            else if kitActive { player.playbackTime = max(0,t) }
            #if os(iOS)
            ListeningHistory.shared.seek(to: position)
            #endif
            info()
        case "eq":
            try setEQ(JSONDecoder().decode(EqualizerGains.self, from: bytes))
        case "rate": if try JSONDecoder().decode(Bool.self,from:bytes) {
            guard let dev=OutputDevice.current(),dev.canMatch else {throw PlayerError("Select wired headphones or a DAC first.")}
            matchedDevice=dev.uid
        } else {matchedDevice=nil; matcher.restore(wait:false)}; info()
        #if os(iOS)
        case "ratings":
            let callback = sink
            ListeningHistory.shared.store.ratings { result in
                switch result {
                case .success(let values): emit(callback,"ratings",["values":values])
                case .failure(let error): emit(callback,"error",["action":"ratings","message":error.localizedDescription])
                }
            }
        case "rateTrack":
            let r = try JSONDecoder().decode(ListeningStore.Rating.self,from:bytes)
            let callback = sink
            ListeningHistory.shared.store.rate(r) { result in
                switch result {
                case .success: emit(callback,"rating",["id":r.id,"value":r.value])
                case .failure(let error): emit(callback,"error",["action":"rating","message":error.localizedDescription])
                }
            }
        case "authorize":
            guard await MusicAuthorization.request() == .authorized else { throw PlayerError("Allow Media & Apple Music access in Settings, or import an audio file.") }
            fallthrough
        #endif
        case "refresh": let dest=try await Task.detached {let lib=try Library.read(); try lib.save(); return Library.cache.path}.value; emit(sink,"library",["path":dest])
        case "covers": try await Artwork.shared.load(ids:JSONDecoder().decode([String].self,from:bytes),sink:sink)
        #if os(iOS)
        case "prompt": try MobileLibrary.shared.prompt(JSONDecoder().decode(MobileLibrary.QueryPrompt.self, from: bytes), sink: sink)
        case "open": try MobileLibrary.shared.pick(sink: sink)
        #else
        case "open":
            let p=NSOpenPanel(); p.allowedContentTypes=[.audio]; p.allowsMultipleSelection=true
            if p.runModal() == .OK { let json=try JSONEncoder().encode(p.urls.map(Track.loose)); emit(sink,"files",["tracks":try JSONSerialization.jsonObject(with:json)]) }
        #endif
        case "info": info()
        default: break
        }
    }
}
@_cdecl("pw_connect") public func pwConnect(_ callback: @convention(c) (UnsafePointer<CChar>)->Void) { MainActor.assumeIsolated { Engine.shared.sink = callback
    #if os(iOS)
    MobileSession.shared.observe()
    #endif
 } }
@_cdecl("pw_send") public func pwSend(_ method: UnsafePointer<CChar>,_ text: UnsafePointer<CChar>) {
    let name=String(cString:method), bytes=Data(String(cString:text).utf8)
    Task { @MainActor in do {try await Engine.shared.command(name,bytes)} catch {
        let engine = Engine.shared
        if (name == "play" || name == "toggle") && UnavailableTrack.matches(error) {
            engine.stop();
            emit(engine.sink,"unavailable",["id":engine.id])
        } else { emit(engine.sink,"error",["action":name,"message":error.localizedDescription]) }
    } }
}
@_cdecl("pw_pump") public func pwPump() { RunLoop.current.run(until:Date(timeIntervalSinceNow:0.02)) }
@_cdecl("pw_shutdown") public func pwShutdown() { MainActor.assumeIsolated { let e=Engine.shared; e.stop(); e.matcher.restore(wait:true) } }

#if os(macOS)
@_cdecl("pw_activate_existing") public func activateExisting() {
    guard let identifier = Bundle.main.bundleIdentifier else {return}
    let me = ProcessInfo.processInfo.processIdentifier
    let other = NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
        .first { $0.processIdentifier != me && !$0.isTerminated }
    _ = other?.activate(options: [])
}

#endif
