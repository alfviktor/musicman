import Foundation
#if os(iOS)
import AVFAudio
#endif
import MediaPlayer
import MusicKit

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

// MusicKit can wrap its service watchdog error inside a generic preparation failure.
enum PlaybackService {
    enum Failure { case timeout, missingQueue }
    static func failure(_ error: Error) -> Failure? {
        var cause: NSError? = error as NSError
        for _ in 0..<6 {
            guard let e = cause else { break }
            if e.domain == "MPMusicPlayerControllerErrorDomain" && e.code == 1 { return .missingQueue }
            if (e.domain == "MPMusicPlayerControllerErrorDomain" && e.code == 9)
                || (e.domain == MPErrorDomain && e.code == MPError.Code.requestTimedOut.rawValue) { return .timeout }
            cause = e.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return nil
    }
    static func timedOut(_ error: Error) -> Bool { failure(error) == .timeout }
}

@MainActor struct PlaybackRoute {
    #if os(iOS)
    let epoch = MobileSession.shared.epoch
    #else
    let output = OutputDevice.current()?.uid
    #endif

    func check() throws {
        #if os(iOS)
        let changed = epoch != MobileSession.shared.epoch
        #else
        let changed = output != OutputDevice.current()?.uid
        #endif
        if changed { throw PlayerError("Output changed. Press Play to resume.") }
    }
}

@MainActor final class StreamPrimer {
    let id: String
    var preparation: Task<Void, Error>?
    init(id: String) { self.id = id }
}

extension Engine {
    func prime(_ track: Track) async {
        guard playbackID == 0, !transitioning, !kitActive, local == nil, filtered == nil,
              track.file == nil, primer == nil, MusicAuthorization.currentStatus == .authorized else { return }
        let candidate = StreamPrimer(id: track.id)
        primer = candidate
        guard let song = try? await song(for: track), primer === candidate, !transitioning else { return }
        #if os(iOS)
        // Another app may still own the route. A metadata lookup is enough in that case.
        guard !AVAudioSession.sharedInstance().isOtherAudioPlaying else { return }
        #endif
        player.queue = [song]
        // No playback, route changes, matching, history or transport events while warming.
        candidate.preparation = Task { try Task.checkCancellation(); try await player.prepareToPlay() }
    }

    func requestStream(prepareOnly: Bool, on route: PlaybackRoute, resumeAt offset: Double = 0) async throws {
        let clock = ContinuousClock()
        for attempt in 0...1 {
            try route.check()
            do {
                if prepareOnly { try await player.prepareToPlay() }
                else { try await player.play() }
                break
            } catch {
                if PlaybackService.failure(error) == .missingQueue {
                    guard attempt == 0, MusicAuthorization.currentStatus == .authorized,
                          stream.bindings.indices.contains(stream.index) else { throw error }
                    let old = stream
                    let entry = old.bindings[old.index]
                    let exact = try await song(for: entry.track)
                    try route.check()
                    guard stream === old, !didFinish else { throw CancellationError() }
                    let observed = !old.observations.isEmpty
                    old.cancel()
                    let replacement = StreamQueue()
                    replacement.bindings = [entry]
                    replacement.occurrence = old.occurrence
                    replacement.revision = old.revision
                    stream = replacement
                    player.queue = [exact]
                    if !prepareOnly && offset > 0 {
                        try await player.prepareToPlay()
                        try route.check()
                        player.playbackTime = min(offset, entry.duration > 0 ? entry.duration : offset)
                    }
                    if observed {
                        observeStream()
                        emit(sink, "restage", ["playbackID": playbackID, "occurrence": replacement.occurrence])
                    }
                    continue
                }
                guard PlaybackService.timedOut(error) else { throw error }
                // The media service can finish buffering the requested recording
                // after its caller timed out. Keep this queue and its saved position.
                let deadline = clock.now.advanced(by: .seconds(6))
                while !player.isPreparedToPlay && clock.now < deadline {
                    try route.check()
                    try await Task.sleep(for: .milliseconds(180))
                }
                try route.check()
                if prepareOnly && player.isPreparedToPlay { return }
                if !prepareOnly && player.state.playbackStatus == .playing { break }
                if attempt == 1 { throw PlayerError("Apple Music is taking too long to respond. Press Play to retry.") }
            }
        }
        guard !prepareOnly else { return }
        var startup = MusicKitStartup()
        let deadline = clock.now.advanced(by: .seconds(12))
        while true {
            do { try route.check() } catch { player.pause(); throw error }
            if startup.advanced(player.state.playbackStatus, at: player.playbackTime) { return }
            guard clock.now < deadline else {
                player.pause()
                throw PlayerError("Apple Music stayed paused. Press Play to retry.")
            }
            try await Task.sleep(for: .milliseconds(100))
        }
    }
}
