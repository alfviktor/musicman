import Combine
import Foundation
import MusicKit

// A one-entry MusicKit queue can end in a pause at zero. Require recent
// evidence from the playing clock before interpreting a reset as completion.
struct StreamBoundary {
    private var last: (position: Double, time: Double)?
    private var pausing = false

    mutating func pause() { last = nil; pausing = true }
    mutating func reset() { self = Self() }

    func nearEnd(duration: Double, now: Double) -> Bool {
        guard let last, duration.isFinite, duration > 0, last.position > 0 else { return false }
        let remaining = duration - last.position
        return remaining >= -1 && remaining <= min(3, duration * 0.4) && now - last.time <= 5
    }

    mutating func ended(_ status: MusicPlayer.PlaybackStatus, at position: Double, duration: Double, now: Double) -> Bool {
        guard position.isFinite else { return false }
        switch status {
        case .playing:
            if !pausing && (position > 0.25 || !nearEnd(duration: duration, now: now)) {
                last = (position, now)
            }
        case .stopped, .paused:
            let resetClock = position <= 0.25 || (duration > 0 && abs(duration - position) <= 0.15)
            let atTail = !pausing && nearEnd(duration: duration, now: now)
            // A pause notification can precede the final time reset by one observation.
            if atTail && !resetClock && abs(duration - position) <= min(3, duration * 0.4) { return false }
            reset()
            return resetClock && atTail
        default:
            reset()
        }
        return false
    }
}

struct StreamPlan: Decodable {
    let playbackID: UInt64
    let revision: UInt64
    let origin: UInt64
    let mode: String
    let tracks: [Track]
}

@MainActor final class StreamQueue {
    struct Entry {
        let track: Track
        let duration: Double
        let source: String
        let rate: Double?
        var revision: UInt64 = 0
        var step: Int = 0
        var mode: String
    }
    var bindings = [Entry]()
    var index = 0
    var occurrence: UInt64 = 0
    var revision: UInt64 = 0
    var boundary = StreamBoundary()
    var prefetch: Task<Void, Never>?
    var observations = Set<AnyCancellable>()

    func cancel() {
        prefetch?.cancel()
        prefetch = nil
        observations.removeAll()
    }
}

extension Engine {
    func song(for track: Track) async throws -> Song {
        if let song = songs[track.id] { return song }
        if let pending = resolving[track.id] { return try await pending.value }
        let pending = Task { try await SongResolver.resolve(track) }
        resolving[track.id] = pending
        defer { resolving[track.id] = nil }
        let song = try await pending.value
        if songOrder.count == 64 { songs[songOrder.removeFirst()] = nil }
        songOrder.append(track.id)
        songs[track.id] = song
        return song
    }

    func streamEntry(_ track: Track, song: Song, mode: String) -> StreamQueue.Entry {
        #if os(macOS)
        let quality = track.package.flatMap(AudioQuality.download)
        let label = quality.map { "Download · " + $0.label } ?? "Apple Music stream"
        let rate = quality?.hz
        #else
        let label = "Apple Music"
        let rate: Double? = nil
        #endif
        return .init(track: track, duration: song.duration ?? track.seconds, source: label, rate: rate, mode: mode)
    }

    func display(_ entry: StreamQueue.Entry) {
        id = entry.track.id
        source = entry.source
        sourceRate = entry.rate
        streamDuration = entry.duration
        streamResumeTime = 0
    }

    func observeStream() {
        let session = stream
        player.state.objectWillChange.merge(with: player.queue.objectWillChange)
            .receive(on: DispatchQueue.main)
            .sink { [weak self, weak session] _ in
                guard let self, let session, self.stream === session else { return }
                self.sampleStream()
            }.store(in: &session.observations)
    }

    private var nativeIndex: Int? {
        guard let current = player.queue.currentEntry else { return nil }
        return player.queue.entries.firstIndex { $0.id == current.id }
    }

    func sampleStream() {
        guard kitActive, !transitioning, !didFinish else { return }
        let clock = ProcessInfo.processInfo.systemUptime
        let status = player.state.playbackStatus
        #if os(iOS)
        if let index = nativeIndex, index != stream.index, stream.bindings.indices.contains(index) {
            let entry = stream.bindings[index]
            let backward = index < stream.index
            #if os(iOS)
            let completed = !backward && stream.boundary.nearEnd(duration: streamDuration, now: clock)
            let lastPosition = ListeningHistory.shared.current?.position ?? 0
            ListeningHistory.shared.finish(completed ? "completed" : "replaced", position: completed ? streamDuration : lastPosition)
            #endif
            stream.index = index
            stream.occurrence += 1
            stream.boundary.reset()
            display(entry)
            playing = status == .playing
            #if os(iOS)
            ListeningHistory.shared.start(entry.track, mode: entry.mode, position: position, duration: duration)
            #endif
            info("continued", ["revision": entry.revision, "step": entry.step, "backward": backward])
        }
        #endif
        let time = player.playbackTime
        if status == .playing, time.isFinite, time > 0 { streamResumeTime = time }
        if stream.boundary.ended(status, at: time, duration: streamDuration, now: clock) {
            finish()
        } else {
            let changed = playing != (status == .playing)
            playing = status == .playing
            if changed { info() }
        }
    }

    #if os(macOS)
    func stage(_ plan: StreamPlan) {
        guard kitActive, !didFinish, plan.playbackID == playbackID,
              plan.revision > stream.revision, plan.origin == stream.occurrence else { return }
        stream.revision = plan.revision
        stream.prefetch?.cancel()
        // RemotePlayerService can abort during a live queue insertion at a track boundary.
        // Let Rust commit the next occurrence on EOF. Only warm its playback metadata here.
        stream.prefetch = Task {
            for track in plan.tracks.prefix(2) {
                guard !Task.isCancelled else { return }
                _ = try? await song(for: track)
            }
        }
    }
    #else
    func stage(_ plan: StreamPlan) {
        sampleStream()
        guard kitActive, !didFinish, plan.playbackID == playbackID,
              plan.origin == stream.occurrence, plan.revision > stream.revision,
              let current = nativeIndex, current == stream.index else { return }
        let session = stream
        let previous = session.prefetch
        previous?.cancel()
        session.revision = plan.revision
        session.prefetch = Task { [weak self] in
            // An insert already submitted to MusicKit must settle before editing its entries.
            await previous?.value
            guard let self, !Task.isCancelled else { return }
            var resolved = [(entry: StreamQueue.Entry, song: Song)]()
            for (step, track) in plan.tracks.enumerated() {
                guard track.file == nil else { break }
                do {
                    let song = try await self.song(for: track)
                    guard !Task.isCancelled else { return }
                    var entry = self.streamEntry(track, song: song, mode: plan.mode)
                    guard self.canStage(entry) else { break }
                    entry.revision = plan.revision
                    entry.step = step
                    resolved.append((entry, song))
                    if resolved.count == 1 && session.bindings.count == current + 1 && plan.tracks.count > 1 {
                        await self.applyStreamEntries(resolved, startingAt: current, plan: plan, session: session)
                    }
                } catch {
                    if Task.isCancelled { return }
                    if !UnavailableTrack.matches(error) { break }
                }
            }
            await self.applyStreamEntries(resolved, startingAt: current, plan: plan, session: session)
        }
    }

    private func applyStreamEntries(_ resolved: [(entry: StreamQueue.Entry, song: Song)], startingAt current: Int,
                                    plan: StreamPlan, session: StreamQueue) async {
        sampleStream()
        guard !Task.isCancelled, session === stream, !didFinish, session.revision == plan.revision else { return }
        guard plan.origin == session.occurrence, nativeIndex == current else {
            emit(sink, "restage", ["playbackID": playbackID, "occurrence": session.occurrence])
            return
        }
        var entries = self.player.queue.entries
        guard entries.count == session.bindings.count else { return }
        var keep = 0
        while keep < resolved.count && current + 1 + keep < session.bindings.count {
            let i = current + 1 + keep
            guard session.bindings[i].track.id == resolved[keep].entry.track.id else { break }
            session.bindings[i] = resolved[keep].entry
            keep += 1
        }
        let from = current + 1 + keep
        let additions = resolved.dropFirst(keep)
        if from == entries.count {
            guard !additions.isEmpty else { return }
            // insert is acknowledged by the media service. Independent entries preserve repeated songs.
            do {
                try await self.player.queue.insert(additions.map { MusicPlayer.Queue.Entry($0.song) }, position: .tail)
                guard session === self.stream else { return }
                session.bindings.append(contentsOf: additions.map(\.entry))
                self.sampleStream()
            } catch { /* The end-of-track path can still resolve the successor. */ }
        } else {
            // Replace the entire changed suffix in one edit. Submitting a remove
            // and several appends separately can reset MusicKit's playing entry.
            entries.replaceSubrange(from..., with: additions.map { MusicPlayer.Queue.Entry($0.song) })
            session.bindings.replaceSubrange(from..., with: additions.map(\.entry))
            self.player.queue.entries = entries
        }
    }

    private func canStage(_ entry: StreamQueue.Entry) -> Bool {
        guard let uid = matchedDevice else { return true }
        guard let device = OutputDevice.current(), device.uid == uid else { return false }
        return entry.rate.map { abs(device.rate - $0) <= 1 } ?? true
    }
    #endif
}
