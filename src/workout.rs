//! Build a workout rotation from this listener's library, keeping exact recordings.
use crate::library::{Curation, Index, Pick, fold};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Rotation {
    pub rows: Vec<usize>,
    pub picks: Vec<Pick>,
    pub playlists: HashSet<String>,
}

fn training_playlist(name: &str) -> bool {
    let name = fold(name);
    name.split(|c: char| !c.is_alphanumeric()).any(|w| {
        matches!(
            w,
            "workout" | "gym" | "run" | "running" | "training" | "lifting" | "trening"
        )
    })
}

fn bass_tag(text: &str) -> bool {
    let tag: String = fold(text).chars().filter(|c| c.is_alphanumeric()).collect();
    ["drumandbass", "drumbass", "drumnbass", "jungle", "dnb"]
        .iter()
        .any(|s| tag.contains(s))
}

pub fn rap_genre(genre: &str) -> bool {
    let normalized = fold(genre);
    let mut previous = "";
    for word in normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if matches!(word, "rap" | "hiphop" | "grime" | "drill" | "gangsta")
            || (previous == "hip" && word == "hop")
        {
            return true;
        }
        previous = word;
    }
    false
}

impl Rotation {
    pub fn build(data: &Index, ids: &HashMap<String, usize>, curation: &Curation) -> Self {
        let count = data.tracks.len();
        let mut replay = vec![0_u32; count];
        let mut gym = vec![0_u32; count];
        let mut bass = vec![false; count];
        let mut artist_rotation: HashMap<String, u32> = HashMap::new();
        let mut result = Self::default();
        for mix in &data.playlists {
            let training = training_playlist(&mix.name);
            let history = fold(&mix.name).contains("replay");
            let dnb = bass_tag(&mix.name);
            if training {
                result.playlists.insert(mix.key().to_owned());
            }
            if !(training || history || dnb) {
                continue;
            }
            let mut seen = HashSet::new();
            for &i in mix
                .ids
                .iter()
                .filter_map(|id| ids.get(id))
                .filter(|&&i| seen.insert(i))
            {
                replay[i] += u32::from(history);
                gym[i] += u32::from(training);
                bass[i] |= dnb;
                if training || history {
                    *artist_rotation
                        .entry(fold(&data.tracks[i].artist))
                        .or_default() += 1;
                }
            }
        }
        let mut pools: [Vec<(i32, usize)>; 3] = Default::default();
        for (i, track) in data.tracks.iter().enumerate() {
            if curation.excludes_recording(track) {
                continue;
            }
            let artist = fold(&track.artist);
            let genre = fold(track.genre.as_deref().unwrap_or_default());
            let title = fold(&track.title);
            let favorite = [
                "metrik",
                "matrix & futurebound",
                "tantrum desire",
                "drumsound & bassline smith",
            ]
            .iter()
            .any(|a| artist == *a || artist.starts_with(&format!("{a} &")));
            if curation.omit_playlists
                && !favorite
                && track.play_count == 0
                && replay[i] == 0
                && !curation.included.contains(&track.id)
            {
                continue;
            }
            let dnb = bass[i] || bass_tag(&genre) || favorite;
            let energetic = dnb
                || [
                    "dance",
                    "house",
                    "trance",
                    "techno",
                    "breakbeat",
                    "dubstep",
                    "hip-hop",
                    "hip hop",
                    "rap",
                    "fitness",
                ]
                .iter()
                .any(|s| genre.contains(s));
            if gym[i] == 0
                && ([
                    "ambient",
                    "meditation",
                    "soundtrack",
                    "classical",
                    "downtempo",
                ]
                .iter()
                .any(|s| genre.contains(s))
                    || ["acoustic", "brown noise", "piano version", "ambient mix"]
                        .iter()
                        .any(|s| title.contains(s)))
            {
                continue;
            }
            let artist_hits = artist_rotation.get(&artist).copied().unwrap_or(0);
            let essential = artist.contains("metrik")
                && matches!(
                    fold(&track.album)
                        .trim_end_matches(" ep")
                        .trim_end_matches(" -"),
                    "between worlds" | "metrik"
                );
            let group = if essential {
                1
            } else if gym[i] > 0 {
                0
            } else if dnb && (favorite || bass[i] || artist_hits > 0 || track.play_count > 0) {
                1
            } else if energetic && (replay[i] > 0 || track.play_count >= 5) {
                2
            } else {
                continue;
            };
            let age = track
                .year
                .filter(|y| *y > 1900)
                .map_or(0, |y| (2020 - y).clamp(0, 20));
            let score = (gym[i].min(4) * 20
                + replay[i].min(6) * 16
                + track.play_count.saturating_add(1).ilog2().min(8) * 5
                + artist_hits.min(12)) as i32
                + i32::from(dnb) * 10
                + i32::from(essential) * 240
                + age;
            pools[group].push((score, i));
        }
        let mut releases = HashSet::new();
        for (pool, label) in
            pools
                .iter_mut()
                .zip(["Training rotation", "Drum & bass gems", "High rotation"])
        {
            pool.sort_by_key(|&(score, i)| (std::cmp::Reverse(score), &data.tracks[i].id));
            let mut artists = HashMap::new();
            let mut card_artists = HashMap::new();
            let mut tracks_per_release = HashMap::new();
            let mut titles = HashSet::new();
            let mut cards = 0;
            let mut kept = 0;
            for &(_, i) in pool.iter() {
                let t = &data.tracks[i];
                let artist = fold(&t.artist);
                let artist_count = artists.entry(artist.clone()).or_insert(0);
                let album_key = (t.album_artist.clone(), t.album.clone());
                let release_count = tracks_per_release.entry(album_key.clone()).or_insert(0);
                if *artist_count >= 5
                    || *release_count >= 3
                    || !titles.insert((artist, fold(&t.title)))
                {
                    continue;
                }
                *artist_count += 1;
                *release_count += 1;
                result.rows.push(i);
                kept += 1;
                let cover_count = card_artists.entry(t.album_artist.clone()).or_insert(0);
                if cards < 6
                    && *cover_count < 2
                    && !t.album.is_empty()
                    && releases.insert(album_key)
                {
                    result.picks.push(Pick {
                        group: label.into(),
                        artist: t.album_artist.clone(),
                        album: t.album.clone(),
                    });
                    *cover_count += 1;
                    cards += 1;
                }
                if kept == 32 {
                    break;
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Mix, Track};

    fn song(id: &str, artist: &str, album: &str, genre: &str, plays: u32) -> Track {
        let mut t = Track::loose(id);
        t.title = id.into();
        t.artist = artist.into();
        t.album_artist = artist.into();
        t.album = album.into();
        t.genre = Some(genre.into());
        t.play_count = plays;
        t
    }

    #[test]
    fn workout_uses_run_history_bass_affinity_and_repeated_plays() {
        let data = Index {
            tracks: vec![
                song("run", "Runner", "Race", "Rock", 0),
                song("deep", "Metrik", "Between Worlds - EP", "Dance", 0),
                song("pulse", "Producer", "Club", "House", 12),
                song("noise", "Noise", "Brown", "Ambient", 1200),
                song("one-off", "Unrelated", "Pop", "Dance", 1),
                song("replayed", "DJ", "Live", "Trance", 0),
            ],
            playlists: vec![
                Mix {
                    name: "Drum & Run".into(),
                    ids: vec!["run".into()],
                    persistent_key: None,
                },
                Mix {
                    name: "Replay 2024".into(),
                    ids: vec!["noise".into(), "replayed".into()],
                    persistent_key: None,
                },
            ],
        };
        let ids = data
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.clone(), i))
            .collect();
        let result = Rotation::build(&data, &ids, &Curation::default());
        assert_eq!(result.rows, [0, 1, 5, 2]);
        assert!(result.playlists.contains("Drum & Run"));
        assert_eq!(result.picks[1].group, "Drum & bass gems");
    }

    #[test]
    fn switching_modes_preserves_the_queue_and_work_curation() {
        use crate::library::{Library, Mode, Page};
        let mut lib = Library::default();
        let t = song("favorite", "Metrik", "Metrik", "Dance", 2);
        lib.c.included.insert(t.id.clone());
        lib.queue.ids.push(t.id.clone());
        lib.queue.position = Some(0);
        lib.add_file(t);
        lib.rebuild();
        assert_eq!(lib.rows(&Page::Work, ""), [0]);
        lib.switch_mode(Mode::Workout);
        assert!(lib.c.included.is_empty());
        lib.c.excluded.insert("favorite".into());
        lib.switch_mode(Mode::Work);
        assert_eq!(lib.rows(&Page::Work, ""), [0]);
        assert!(lib.c.excluded.is_empty());
        assert_eq!(lib.queue.ids, ["favorite"]);
        assert_eq!(lib.queue.position, Some(0));
    }
}
