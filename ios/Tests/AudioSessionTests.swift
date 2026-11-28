import AVFAudio
import MusicKit
import MediaPlayer
import XCTest
@testable import Musicman

@MainActor
final class AudioSessionTests: XCTestCase {
    private let engine = Engine.shared
    private let audio = AVAudioSession.sharedInstance()

    // The host app registers its normal interruption and route observers at launch.
    private func notify(_ name: Notification.Name, _ userInfo: [String: Any]) async throws {
        NotificationCenter.default.post(name: name, object: audio, userInfo: userInfo)
        try await Task.sleep(for: .milliseconds(100))
    }

    func testAppleMusicStartRequiresAnAdvancingPlayingClock() {
        var startup = MusicKitStartup()
        XCTAssertFalse(startup.advanced(.paused, at: 0))
        XCTAssertFalse(startup.advanced(.playing, at: 30))
        XCTAssertFalse(startup.advanced(.playing, at: 30))
        XCTAssertFalse(startup.advanced(.interrupted, at: 30))
        XCTAssertFalse(startup.advanced(.playing, at: 30.1))
        XCTAssertFalse(startup.advanced(.playing, at: 0))
        XCTAssertTrue(startup.advanced(.playing, at: 0.1))
    }

    func testPlaybackWatchdogRetryIsLimitedToServiceTimeouts() {
        let timeout = NSError(domain: "MPMusicPlayerControllerErrorDomain", code: 9)
        let wrapped = NSError(domain: "MPMusicPlayerControllerErrorDomain", code: 6,
                              userInfo: [NSUnderlyingErrorKey: timeout])
        XCTAssertTrue(PlaybackService.timedOut(wrapped))
        XCTAssertFalse(PlaybackService.timedOut(NSError(domain: MPErrorDomain, code: MPError.Code.permissionDenied.rawValue)))
        XCTAssertFalse(PlaybackService.timedOut(UnavailableTrack("Recording unavailable")))
    }

    func testMissingQueueRecoveryDistinguishesAuthorizationAndUnavailableRecordings() {
        let missing = NSError(domain: "MPMusicPlayerControllerErrorDomain", code: 1)
        let wrapped = NSError(domain: "player", code: 6, userInfo: [NSUnderlyingErrorKey: missing])
        XCTAssertEqual(PlaybackService.failure(wrapped), .missingQueue)
        XCTAssertNil(PlaybackService.failure(NSError(domain: MPErrorDomain, code: MPError.Code.permissionDenied.rawValue)))
        XCTAssertFalse(UnavailableTrack.matches(missing))
    }

    func testStreamEndWhenMusicKitRewindsAndPausesOrStops() {
        for terminal in [MusicPlayer.PlaybackStatus.paused, .stopped] {
            var boundary = StreamBoundary()
            XCTAssertFalse(boundary.ended(.paused, at: 0, duration: 252, now: 1))
            XCTAssertFalse(boundary.ended(.playing, at: 250.5, duration: 252, now: 2))
            XCTAssertFalse(boundary.ended(.playing, at: 251.5, duration: 252, now: 3))
            XCTAssertFalse(boundary.ended(.playing, at: 0, duration: 252, now: 3.45))
            XCTAssertTrue(boundary.ended(terminal, at: 0, duration: 252, now: 3.5))
            XCTAssertFalse(boundary.ended(terminal, at: 0, duration: 252, now: 4))
        }
    }

    func testStreamEndCanPublishPauseBeforeTheClockResets() {
        var boundary = StreamBoundary()
        XCTAssertFalse(boundary.ended(.playing, at: 103.8, duration: 105, now: 0))
        XCTAssertFalse(boundary.ended(.paused, at: 104.7, duration: 105, now: 1))
        XCTAssertTrue(boundary.ended(.paused, at: 0, duration: 105, now: 1.1))
    }

    func testPauseSeekInterruptionAndStartupDoNotAdvanceTheQueue() {
        var boundary = StreamBoundary()
        XCTAssertFalse(boundary.ended(.stopped, at: 0, duration: 252, now: 0))
        XCTAssertFalse(boundary.ended(.playing, at: 12, duration: 252, now: 1))
        XCTAssertFalse(boundary.ended(.paused, at: 0, duration: 252, now: 2))
        for interrupt in [true, false] {
            XCTAssertFalse(boundary.ended(.playing, at: 251, duration: 252, now: 3))
            if interrupt {
                XCTAssertFalse(boundary.ended(.interrupted, at: 251, duration: 252, now: 3.2))
            } else {
                boundary.pause()
                XCTAssertFalse(boundary.ended(.playing, at: 251.1, duration: 252, now: 3.1))
            }
            XCTAssertFalse(boundary.ended(.paused, at: 0, duration: 252, now: 4))
        }
        XCTAssertFalse(boundary.ended(.playing, at: 251, duration: 252, now: 5))
        boundary.reset() // Seeking backwards from the end
        XCTAssertFalse(boundary.ended(.paused, at: 0, duration: 252, now: 5.1))
    }

    func testFileSessionInterruptionCannotPauseLibraryPlayback() async throws {
        try MobileSession.shared.activateForFile()
        MobileSession.shared.releaseFileSession()
        let before = MobileSession.shared.epoch
        let previous = (engine.kitActive, engine.playing)
        defer { (engine.kitActive, engine.playing) = previous }
        // Exercise the interruption handler without requesting an audible stream.
        engine.kitActive = true
        engine.playing = true
        try await notify(AVAudioSession.interruptionNotification, [
            AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue
        ])
        XCTAssertEqual(MobileSession.shared.epoch, before, "A file-session interruption cancelled a library start.")
        XCTAssertTrue(engine.playing)
    }

    func testUnplugStillCancelsAPendingLibraryStart() async throws {
        MobileSession.shared.releaseFileSession()
        let before = MobileSession.shared.epoch
        try await notify(AVAudioSession.routeChangeNotification, [
            AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
        ])
        XCTAssertGreaterThan(MobileSession.shared.epoch, before)
    }

    func testFilePlaybackAdvancesAndPausesOnInterruptionAndUnplug() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".caf")
        defer { try? FileManager.default.removeItem(at: url) }
        let format = try XCTUnwrap(AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 1))
        let buffer = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 48000))
        buffer.frameLength = buffer.frameCapacity
        let samples = try XCTUnwrap(buffer.floatChannelData?[0])
        samples.update(repeating: 0, count: Int(buffer.frameLength))
        do {
            let file = try AVAudioFile(forWriting: url, settings: format.settings)
            for _ in 0..<10 { try file.write(from: buffer) }
        }

        let sink = engine.sink
        let previousGains = engine.gains
        engine.sink = nil
        defer {
            engine.stop()
            engine.gains = previousGains
            MobileSession.shared.releaseFileSession()
            engine.sink = sink
        }
        // This test exercises the AVAudioPlayer route, independent of the host’s saved EQ.
        try engine.setEQ(EqualizerGains(low: 0, mid: 0, high: 0))
        try await engine.play(.loose(url), prepareOnly: false, startAt: 0)
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertGreaterThan(try XCTUnwrap(engine.local).currentTime, 0)
        XCTAssertTrue(engine.playing)

        try await notify(AVAudioSession.interruptionNotification, [
            AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue
        ])
        XCTAssertFalse(engine.playing)
        XCTAssertFalse(try XCTUnwrap(engine.local).isPlaying)

        try await engine.command("toggle", Data())
        XCTAssertTrue(try XCTUnwrap(engine.local).isPlaying)
        try await notify(AVAudioSession.routeChangeNotification, [
            AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
        ])
        XCTAssertFalse(engine.playing)
        XCTAssertFalse(try XCTUnwrap(engine.local).isPlaying)
    }
}
