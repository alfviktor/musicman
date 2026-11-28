import Foundation
import OSLog
import SQLite3

struct Listen {
    let key = UUID().uuidString
    let track: Track
    let mode: String
    let started: Double
    var updated: Double
    var outcome = "playing"
    var duration: Double
    var heard = 0.0
    var position: Double
    var uptime: Double
    var playing = true
    var pauses = 0
    var interruptions = 0

    mutating func sample(at next: Double, playing nowPlaying: Bool, uptime now: Double) {
        guard next.isFinite, now >= uptime else { return }
        if playing { heard += min(now - uptime, max(0, next - position)) }
        position = max(0, next)
        uptime = now
        if playing && !nowPlaying { pauses += 1 }
        playing = nowPlaying
        outcome = playing ? "playing" : "paused"
    }
}

final class ListeningStore: @unchecked Sendable {
    static let location = URL.applicationSupportDirectory.appendingPathComponent("Pocketwheel/Listening/listening.sqlite3")
    private let url: URL
    private let queue = DispatchQueue(label: "dev.musicman.listening", qos: .utility)
    private var handle: OpaquePointer?
    private let log = Logger(subsystem: "dev.musicman.player", category: "listening")
    init(url: URL = ListeningStore.location) { self.url = url }
    deinit { if let handle { sqlite3_close(handle) } }

    private struct Failure: LocalizedError {
        let detail: String
        var errorDescription: String? { detail }
    }
    private func database() throws -> OpaquePointer {
        if let handle { return handle }
        let folder = url.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var resource = URLResourceValues()
        resource.isExcludedFromBackup = true
        var directory = folder
        try directory.setResourceValues(resource)
        var connection: OpaquePointer?
        let result = sqlite3_open_v2(url.path, &connection, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE, nil)
        guard result == SQLITE_OK, let db = connection else {
            if let connection { sqlite3_close(connection) }
            throw Failure(detail: "Could not open listening history (\(result)).")
        }
        sqlite3_busy_timeout(db, 1500)
        let schema = """
        PRAGMA journal_mode=DELETE;
        BEGIN;
        CREATE TABLE IF NOT EXISTS listens (
          session_id TEXT PRIMARY KEY, track_id TEXT NOT NULL, title TEXT NOT NULL, artist TEXT NOT NULL,
          album TEXT NOT NULL, mode TEXT NOT NULL, started_at REAL NOT NULL, updated_at REAL NOT NULL,
          duration_seconds REAL NOT NULL, heard_seconds REAL NOT NULL, last_position REAL NOT NULL,
          outcome TEXT NOT NULL, pauses INTEGER NOT NULL, interruptions INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS listens_track_mode ON listens(track_id, mode);
        CREATE TABLE IF NOT EXISTS ratings (
          track_id TEXT PRIMARY KEY, title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL,
          rating INTEGER NOT NULL CHECK(rating BETWEEN 1 AND 5), rated_at REAL NOT NULL);
        CREATE VIEW IF NOT EXISTS track_insights AS
          SELECT l.track_id, l.mode, l.title, l.artist, l.album, COUNT(*) AS plays,
            SUM(l.outcome='skipped') AS skips, SUM(l.outcome='skipped' AND l.heard_seconds<30) AS early_skips,
            SUM(l.outcome='completed') AS completions, SUM(l.outcome='replaced') AS switched_away,
            ROUND(AVG(l.heard_seconds),2) AS avg_listened_seconds,
            ROUND(SUM(l.heard_seconds),2) AS total_listened_seconds,
            MAX(l.updated_at) AS last_heard_at, r.rating
          FROM listens l LEFT JOIN ratings r USING(track_id) GROUP BY l.track_id,l.mode;
        UPDATE listens SET outcome='closed' WHERE outcome IN ('playing','paused');
        COMMIT;
        """
        guard sqlite3_exec(db, schema, nil, nil, nil) == SQLITE_OK else {
            let message = String(cString: sqlite3_errmsg(db)); sqlite3_close(db)
            throw Failure(detail: message)
        }
        handle = db
        return db
    }
    private enum Value {
        case text(String), number(Double), integer(Int)
    }
    private func statement(_ sql: String, _ values: [Value], rows: ((OpaquePointer) -> Void)? = nil) throws {
        let db = try database()
        var prepared: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &prepared, nil) == SQLITE_OK, let st = prepared else {
            throw Failure(detail: String(cString: sqlite3_errmsg(db)))
        }
        defer { sqlite3_finalize(st) }
        let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
        for (index, value) in values.enumerated() {
            let column = Int32(index + 1)
            let code: Int32
            switch value {
            case .text(let s): code = sqlite3_bind_text(st, column, s, -1, transient)
            case .number(let n): code = sqlite3_bind_double(st, column, n)
            case .integer(let n): code = sqlite3_bind_int64(st, column, Int64(n))
            }
            guard code == SQLITE_OK else { throw Failure(detail: String(cString: sqlite3_errmsg(db))) }
        }
        var result = sqlite3_step(st)
        while result == SQLITE_ROW { rows?(st); result = sqlite3_step(st) }
        guard result == SQLITE_DONE else { throw Failure(detail: String(cString: sqlite3_errmsg(db))) }
    }
    func save(_ s: Listen) {
        queue.async {
            do {
                try self.statement("""
                  INSERT INTO listens VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)
                  ON CONFLICT(session_id) DO UPDATE SET updated_at=excluded.updated_at,
                    duration_seconds=excluded.duration_seconds, heard_seconds=excluded.heard_seconds,
                    last_position=excluded.last_position,outcome=excluded.outcome,
                    pauses=excluded.pauses,interruptions=excluded.interruptions
                  """, [.text(s.key), .text(s.track.id), .text(s.track.title), .text(s.track.artist),
                        .text(s.track.album), .text(s.mode), .number(s.started), .number(s.updated),
                        .number(s.duration), .number(s.heard), .number(s.position), .text(s.outcome),
                        .integer(s.pauses), .integer(s.interruptions)])
            } catch { self.log.error("Listening checkpoint failed: \(error.localizedDescription, privacy: .public)") }
        }
    }
    struct Rating: Codable {
        let id, title, artist, album: String
        let value: Int
    }
    func rate(_ rating: Rating, completion: @escaping (Result<Void,Error>)->Void) {
        queue.async {
            do {
                guard (0...5).contains(rating.value), !rating.id.isEmpty else { throw Failure(detail:"Choose a rating from 1 to 5.") }
                if rating.value == 0 {
                    try self.statement("DELETE FROM ratings WHERE track_id=?", [.text(rating.id)])
                } else {
                    try self.statement("""
                        INSERT INTO ratings VALUES(?,?,?,?,?,?) ON CONFLICT(track_id) DO UPDATE SET
                        rating=excluded.rating,rated_at=excluded.rated_at,title=excluded.title,artist=excluded.artist,album=excluded.album
                        """, [.text(rating.id),.text(rating.title),.text(rating.artist),.text(rating.album),
                              .integer(rating.value),.number(Date().timeIntervalSince1970)])
                }
                completion(.success(()))
            } catch { completion(.failure(error)) }
        }
    }
    func ratings(_ completion: @escaping (Result<[String:Int],Error>)->Void) {
        queue.async {
            do {
                var map = [String:Int]()
                try self.statement("SELECT track_id,rating FROM ratings", []) { st in
                    if let id = sqlite3_column_text(st,0) { map[String(cString:id)] = Int(sqlite3_column_int(st,1)) }
                }
                completion(.success(map))
            } catch { completion(.failure(error)) }
        }
    }
}

@MainActor final class ListeningHistory {
    static let shared = ListeningHistory()
    let store: ListeningStore
    private(set) var current: Listen?
    private var lastWrite = 0.0
    init(store: ListeningStore = ListeningStore()) { self.store = store }

    func start(_ track: Track, mode: String, position: Double, duration: Double) {
        let date = Date().timeIntervalSince1970
        current = Listen(track: track, mode: mode, started: date, updated: date,
                         duration: duration > 0 ? duration : track.seconds,
                         position: position.isFinite ? max(0,position) : 0, uptime: ProcessInfo.processInfo.systemUptime)
        checkpoint()
    }
    func sample(position: Double, playing: Bool, duration: Double) {
        guard var s = current else { return }
        let changed = playing != s.playing
        s.sample(at: position, playing: playing, uptime: ProcessInfo.processInfo.systemUptime)
        if duration.isFinite && duration > 0 { s.duration = duration }
        current = s
        if changed || (playing && s.uptime-lastWrite >= 15) { checkpoint() }
    }
    func seek(to position: Double) {
        guard position.isFinite else { return }
        current?.position = max(0, position)
        current?.uptime = ProcessInfo.processInfo.systemUptime
    }
    func interrupted() {
        if current?.playing == true { current?.interruptions += 1 }
    }
    func finish(_ requested: String, position: Double) {
        guard var s = current else { return }
        let now = ProcessInfo.processInfo.systemUptime
        var end = requested
        if end == "kitStopped" {
            let untilEnd = s.duration - max(s.position,position)
            end = s.playing && s.duration > 0 && untilEnd <= max(2, now - s.uptime + 0.75) ? "completed" : "stopped"
        }
        let finalPosition = end == "completed" && s.duration > 0 ? s.duration : position
        let pauses = s.pauses
        s.sample(at: finalPosition, playing: false, uptime: now)
        s.pauses = pauses
        s.outcome = end
        current = s
        checkpoint()
        current = nil
    }
    func checkpoint() {
        guard var s = current else { return }
        s.updated = Date().timeIntervalSince1970
        current = s
        lastWrite = s.uptime
        store.save(s)
    }
}
