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
actor Artwork {
    static let shared = Artwork()
    static let directory = Library.cache.deletingLastPathComponent().appendingPathComponent("covers-v1")
    private static func jpeg(_ source: CGImageSource, pixels: Int, to url: URL) -> Bool {
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: pixels, kCGImageSourceCreateThumbnailWithTransform: true]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return false }
        let output = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(output, UTType.jpeg.identifier as CFString, 1, nil) else { return false }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.88] as CFDictionary)
        return CGImageDestinationFinalize(dest) && (try? (output as Data).write(to: url, options: .atomic)) != nil
    }

    static func extract(_ ids: [String]) throws -> [String] {
        let fm = FileManager.default
        try fm.createDirectory(at: directory, withIntermediateDirectories: true)
        var pending = Set(ids.filter { $0.count == 16 && $0.allSatisfy(\.isHexDigit) })
        let path = { (id: String) in directory.appendingPathComponent(id + ".jpg") }
        var found = pending.filter { fm.fileExists(atPath: path($0).path) }
        pending.subtract(found)
        guard !pending.isEmpty else { return Array(found) }
        let library = try ITLibrary(apiVersion: "1.0")
        defer { library.unloadData() }
        for item in library.allMediaItems {
            let id = String(format: "%016llX", item.persistentID.uint64Value)
            guard pending.remove(id) != nil else { continue }
            if autoreleasepool(invoking: {
                guard let data = item.artwork?.imageData,
                      let source = CGImageSourceCreateWithData(data as CFData, nil) else { return false }
                return jpeg(source, pixels: 520, to: path(id))
            }) { found.insert(id) }
            if pending.isEmpty { break }
        }
        return Array(found)
    }

    func thumbnails(_ ids: [String], sink: EventSink?) {
        let fm = FileManager.default
        let sizes = [112, 336]
        for pixels in sizes { try? fm.createDirectory(at: Self.directory.appendingPathComponent(String(pixels)), withIntermediateDirectories: true) }
        for id in Set(ids) where id.count == 16 && id.allSatisfy(\.isHexDigit) {
            let name = id + ".jpg"
            let ready = autoreleasepool {
                guard let source = CGImageSourceCreateWithURL(Self.directory.appendingPathComponent(name) as CFURL,
                        [kCGImageSourceShouldCache: false] as CFDictionary) else { return false }
                return sizes.allSatisfy { pixels in
                    let target = Self.directory.appendingPathComponent(String(pixels)).appendingPathComponent(name)
                    return fm.fileExists(atPath: target.path) || Self.jpeg(source, pixels: pixels, to: target)
                }
            }
            emit(sink, "thumbnail", ["id": id, "ready": ready])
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
    var playbackID: UInt64 = 0
    var stream = StreamQueue()
    var didFinish = false
    var transitioning = false
    var matchedDevice: String?
    let matcher = RateMatcher()
    var songs: [String: Song] = [:]
    var songOrder = [String]()
    var resolving = [String: Task<Song, Error>]()
    var primer: StreamPrimer?
    var position: Double {
        if let time = filtered?.position ?? local?.currentTime { return time }
        guard kitActive else { return 0 }
        let raw = player.playbackTime
        // A disconnected controller can report zero before the user presses Play again.
        if !didFinish && !playing && raw <= 0 { return streamResumeTime }
        return raw
    }
    var streamResumeTime: Double = 0
    var streamDuration: Double = 0
    var duration: Double { filtered?.duration ?? local?.duration ?? (kitActive ? streamDuration : 0) }
    func info(_ kind: String = "state", _ extra: [String: Any] = [:]) {
        #if os(iOS)
        ListeningHistory.shared.sample(position: position, playing: playing, duration: duration)
        MobileRemote.shared.update(playing: playing, position: filtered?.position ?? local?.currentTime ?? 0,
                                   duration: filtered?.duration ?? local?.duration ?? 0)
        #endif
        let device = OutputDevice.current()
        let variant = kitActive ? player.state.audioVariant?.description : nil
        emit(sink,kind,["playbackID":playbackID,"occurrence":stream.occurrence,"stream":kitActive,"id":id,"playing":playing,"source":source,"active":variant ?? (kitActive ? "Unreported by MusicKit" : ""),
                        "output":device?.summary ?? "Output unavailable","matching":matchedDevice != nil,"canMatch":device?.canMatch ?? false,
                        "eqRoute":kitActive ? "MusicKit bypass" : filtered != nil ? "Active on local file" : "Bypassed",
                        "position":position,
                        "duration":duration].merging(extra) { _, new in new })
    }
    func stop(historyReason: String = "closed") {
        if let primer {
            self.primer = nil
            if let preparation = primer.preparation {
                preparation.cancel()
                player.stop()
            }
        }
        #if os(iOS)
        ListeningHistory.shared.finish(historyReason, position: position)
        MobileRemote.shared.release()
        #endif
        stream.cancel()
        stream = StreamQueue()
        didFinish = true
        timer?.invalidate(); timer = nil
        filtered?.stop(); filtered = nil; fileURL = nil
        local?.stop(); local = nil
        if kitActive { player.stop(); kitActive = false }
        playing = false
    }
    func play(_ track: Track, prepareOnly: Bool, startAt: Double, mode: String = "Work", transition: String = "replaced", playbackID: UInt64 = 0) async throws {
        guard !transitioning else { throw PlayerError("Playback is already loading.") }
        transitioning = true; defer { transitioning = false }
        let preparation = primer?.id == track.id ? primer?.preparation : nil
        if preparation != nil { primer = nil }
        stop(historyReason: transition)
        self.playbackID = playbackID
        didFinish = false
        streamDuration = track.seconds; id = track.id; source = ""; sourceRate = nil
        let route = PlaybackRoute()
        #if os(iOS)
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
            if !prepareOnly { try route.check() }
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
            let song = try await song(for: track)
            let entry = streamEntry(track, song: song, mode: mode)
            display(entry)
            stream.bindings = [entry]
            if let preparation {
                // Adopt the silent preparation already in flight for this exact selection.
                _ = await preparation.result
                try route.check()
            } else { player.queue = [song] }
            kitActive = true
            #if os(macOS)
            if prepareOnly && ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26 {
                if #available(macOS 26.4, *) { player.queue.affectsListeningHistory = false }
            }
            #endif
            if (prepareOnly || startAt > 0) && (preparation == nil || !player.isPreparedToPlay) {
                try await requestStream(prepareOnly: true, on: route)
            }
            if startAt > 0 {streamResumeTime = min(startAt,song.duration ?? startAt); player.playbackTime = streamResumeTime}
            if !prepareOnly {
                try await match()
                try await requestStream(prepareOnly: false, on: route, resumeAt: streamResumeTime)
                if player.state.repeatMode != MusicPlayer.RepeatMode.none { player.state.repeatMode = MusicPlayer.RepeatMode.none }
                if player.state.shuffleMode != MusicPlayer.ShuffleMode.off { player.state.shuffleMode = MusicPlayer.ShuffleMode.off }
            }
        }
        if prepareOnly { info("prepared"); stop(); return }
        playing = true
        #if os(iOS)
        ListeningHistory.shared.start(track, mode: mode, position: position, duration: duration)
        if !kitActive { MobileRemote.shared.claim(track) }
        #endif
        info("started")
        if kitActive { observeStream() }
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, !self.transitioning, !self.didFinish else { return }
                self.sampleStream()
                if !self.didFinish { self.info() }
            }
        }
        self.timer = timer
        RunLoop.main.add(timer, forMode: .common)
    }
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
        guard !didFinish else { return }
        didFinish = true
        stream.cancel()
        #if os(iOS)
        ListeningHistory.shared.finish("completed", position: duration)
        #endif
        timer?.invalidate(); timer = nil; playing = false; info("ended")
    }
    nonisolated func audioPlayerDidFinishPlaying(_ player:AVAudioPlayer,successfully flag:Bool) {
        Task { @MainActor in guard player === self.local else {return}; if flag {self.finish()} else {self.decodeFailed(player)} }
    }
    private func decodeFailed(_ player: AVAudioPlayer) {
        guard player === local else { return }
        stop(historyReason: "unavailable")
        emit(sink, "unavailable", ["playbackID":playbackID,"id":id])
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
            struct Start: Decodable { let startAt: Double?; let mode: String?; let transition: String?; let playbackID: UInt64? }
            do {
                let decoder = JSONDecoder()
                let track = try decoder.decode(Track.self,from:bytes)
                let start = try decoder.decode(Start.self,from:bytes)
                try await play(track,prepareOnly:method=="prepare",startAt:max(0,start.startAt ?? 0),
                               mode: start.mode == "Workout" ? "Workout" : "Work", transition: start.transition == "skipped" ? "skipped" : "replaced", playbackID: start.playbackID ?? 0)
            } catch {stop(historyReason: "error"); info(); throw error}
        case "warm":
            await prime(try JSONDecoder().decode(Track.self, from: bytes))
        case "upcoming":
            stage(try JSONDecoder().decode(StreamPlan.self, from: bytes))
        case "endStream":
            if try JSONDecoder().decode(UInt64.self, from: bytes) == playbackID { stop(); info() }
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
                    streamResumeTime = max(0, player.playbackTime)
                    stream.boundary.pause()
                    player.pause()
                    playing = false
                } else {
                    stream.boundary.reset()
                    transitioning = true
                    defer { transitioning = false }
                    try await requestStream(prepareOnly: false, on: PlaybackRoute(), resumeAt: streamResumeTime)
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
            else if kitActive { stream.boundary.reset(); streamResumeTime = max(0,t); player.playbackTime = streamResumeTime }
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
        case "refresh":
            #if os(macOS)
            let _: Bool = try await MacLibraryWorker.shared.run("refresh", input: true)
            #else
            try await Task.detached { try Library.read().save() }.value
            #endif
            emit(sink, "library", ["path": Library.cache.path])
        case "covers":
            let ids = try JSONDecoder().decode([String].self, from: bytes)
            #if os(macOS)
            let found: [String] = try await MacLibraryWorker.shared.run("artwork", input: ids)
            for id in found { emit(sink, "cover", ["id": id]) }
            #else
            try await Artwork.shared.load(ids: ids, sink: sink)
            #endif
        #if os(macOS)
        case "thumbnails":
            await Artwork.shared.thumbnails(try JSONDecoder().decode([String].self, from: bytes), sink: sink)
        #endif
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
            emit(engine.sink,"unavailable",["playbackID":engine.playbackID,"id":engine.id])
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
