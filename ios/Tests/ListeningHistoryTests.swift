import Foundation
import SQLite3
import XCTest
@testable import Musicman

@MainActor
final class ListeningHistoryTests: XCTestCase {
    private var track: Track {
        Track(id:"test:1",title:"Listener's choice",artist:"Producer",album:"EP",albumArtist:"Producer",disc:1,number:1,seconds:200,file:nil)
    }
    private func visit() -> Listen {
        Listen(track:track,mode:"Workout",started:1000,updated:1000,duration:200,position:60,uptime:0)
    }

    func testListeningTimeExcludesResumeOffsetPausesStallsAndSeeks() {
        var s = visit()
        s.sample(at:70,playing:true,uptime:10)
        s.sample(at:70,playing:true,uptime:15)
        s.sample(at:72,playing:false,uptime:17)
        s.sample(at:72,playing:true,uptime:100)
        s.position=150 // Native seek reanchors the media clock.
        s.sample(at:153,playing:true,uptime:103)
        s.sample(at:20,playing:true,uptime:104)
        XCTAssertEqual(s.heard,15)
        XCTAssertEqual(s.pauses,1)
    }

    func testDatabaseReportsRealPlaysAndIndependentEditableRating() async throws {
        let directory=FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer {try? FileManager.default.removeItem(at:directory)}
        let url=directory.appendingPathComponent("listening.sqlite3")
        let store=ListeningStore(url:url)
        var a=visit(); a.heard=11; a.outcome="skipped";store.save(a);store.save(a)
        var b=visit(); b.heard=121; b.outcome="completed";store.save(b)
        var c=visit(); c.heard=3; c.outcome="closed";store.save(c)
        func rate(_ value:Int) async throws {
            try await withCheckedThrowingContinuation { (cont:CheckedContinuation<Void,Error>) in
                store.rate(.init(id: track.id,title: track.title,artist: track.artist,album: track.album,value:value)) { cont.resume(with:$0) }
            }
        }
        func ratings() async throws -> [String:Int] {
            try await withCheckedThrowingContinuation { cont in store.ratings {cont.resume(with:$0)} }
        }
        try await rate(2);try await rate(5)
        let saved=try await ratings()
        XCTAssertEqual(saved,[track.id:5])
        var db:OpaquePointer?
        XCTAssertEqual(sqlite3_open_v2(url.path,&db,SQLITE_OPEN_READONLY,nil),SQLITE_OK)
        defer {sqlite3_close(db)}
        var st:OpaquePointer?
        let sql="SELECT plays,skips,early_skips,completions,avg_listened_seconds,rating FROM track_insights WHERE mode='Workout'"
        XCTAssertEqual(sqlite3_prepare_v2(db,sql,-1,&st,nil),SQLITE_OK)
        XCTAssertEqual(sqlite3_step(st),SQLITE_ROW)
        XCTAssertEqual((0..<4).map{sqlite3_column_int(st,$0)},[3,1,1,1])
        XCTAssertEqual(sqlite3_column_double(st,4),45)
        XCTAssertEqual(sqlite3_column_int(st,5),5)
        sqlite3_finalize(st)
        try await rate(0)
        let cleared=try await ratings();XCTAssertTrue(cleared.isEmpty)
    }
}
