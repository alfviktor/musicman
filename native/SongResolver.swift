import MusicKit

enum SongResolver {
    static func resolve(_ track: Track) async throws -> Song {
        // The Music library index stores the media persistent ID in hex. MusicKit's
        // library filter also accepts its unsigned decimal spelling, even when the
        // Song it returns has an i.* cloud-library ID.
        if track.id.count == 16, let persistentID = UInt64(track.id, radix: 16) {
            var direct = MusicLibraryRequest<Song>()
            direct.filter(matching: \.id, equalTo: MusicItemID(String(persistentID)))
            direct.limit = 1
            if let song = try await direct.response().items.first, matches(song, track) {
                guard song.playParameters != nil else { throw UnavailableTrack("MusicKit could not play this library recording.") }
                return song
            }
        }
        var request = MusicLibraryRequest<Song>()
        request.filter(matching: \.title, equalTo: track.title)
        request.limit = 100
        var batch = try await request.response().items
        var match: Song?
        while true {
            for song in batch where matches(song, track) {
                if let match, match.id != song.id {
                    throw UnavailableTrack("The library recording could not be uniquely identified.")
                }
                match = song
            }
            guard batch.hasNextBatch, let more = try await batch.nextBatch(limit: 100) else { break }
            batch = more
        }
        guard let song = match, song.playParameters != nil else {
            throw UnavailableTrack("MusicKit could not identify a playable copy.")
        }
        return song
    }

    private static func matches(_ song: Song, _ track: Track) -> Bool {
        song.title == track.title && (track.artist.isEmpty || song.artistName == track.artist)
            && (track.album.isEmpty || song.albumTitle == track.album)
            && (song.trackNumber == nil || track.number == 0 || song.trackNumber == track.number)
            && (song.discNumber == nil || track.disc == 0 || song.discNumber == track.disc)
            && (song.duration == nil || track.seconds == 0 || abs(song.duration! - track.seconds) < 2)
    }
}
