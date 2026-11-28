use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("macOS home directory"))
}
pub fn cache() -> PathBuf {
    home().join("Library/Caches/inc.zeroone.Pocketwheel")
}
pub fn cover_path(id: &str) -> PathBuf {
    #[cfg(target_os = "ios")]
    if let Some(folder) = id
        .strip_prefix("file:///Imports/")
        .and_then(|s| s.split('/').next())
        && folder.len() == 36
        && folder.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        return cache().join("covers-v1").join(format!("{folder}.jpg"));
    }
    cache().join("covers-v1").join(format!("{id}.jpg"))
}
#[cfg(target_os = "macos")]
pub fn thumbnail_path(id: &str, pixels: u16) -> PathBuf {
    cache()
        .join("covers-v1")
        .join(pixels.to_string())
        .join(format!("{id}.jpg"))
}
pub fn settings() -> PathBuf {
    home().join("Library/Application Support/Pocketwheel")
}
pub fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
}
pub fn save<T: Serialize>(name: &str, data: &T) -> io::Result<()> {
    let dir = settings();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(data)?)?;
    fs::rename(tmp, dir.join(name))
}
pub fn optional<T: serde::de::DeserializeOwned>(name: &str) -> io::Result<Option<T>> {
    match read(&settings().join(name)) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub disc: i32,
    pub number: i32,
    pub seconds: f64,
    pub file: Option<String>,
    pub package: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    #[serde(default)]
    pub play_count: u32,
}
impl Track {
    fn filter_text(&self) -> Box<str> {
        fold(&format!("{} {} {}", self.title, self.artist, self.album)).into_boxed_str()
    }
    pub fn loose(url: &str) -> Self {
        let name = url::Url::parse(url)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .and_then(|p| {
                p.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| url.to_owned());
        Self {
            id: url.into(),
            title: name,
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            disc: 0,
            number: 0,
            seconds: 0.,
            file: Some(url.into()),
            package: None,
            genre: None,
            year: None,
            play_count: 0,
        }
    }
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mix {
    pub name: String,
    pub ids: Vec<String>,
    pub persistent_key: Option<String>,
}
impl Mix {
    pub fn key(&self) -> &str {
        self.persistent_key.as_deref().unwrap_or(&self.name)
    }
}
#[derive(Deserialize, Default)]
pub struct Index {
    pub tracks: Vec<Track>,
    pub playlists: Vec<Mix>,
}
#[derive(Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Curation {
    pub playlists: HashSet<String>,
    pub artists: HashSet<String>,
    pub soundtrack_genre: bool,
    pub omit_playlists: bool,
    pub exclude_rap: bool,
    pub rap_recordings: HashSet<String>,
    pub shelves: Vec<Shelf>,
    pub primary_shelf: Option<String>,
    pub included: HashSet<String>,
    pub excluded: HashSet<String>,
    pub hidden: HashSet<String>,
}
#[derive(Deserialize, Serialize)]
pub struct Shelf {
    pub name: String,
    #[serde(default)]
    pub albums: Vec<(String, String)>,
    #[serde(default)]
    pub tracks: Vec<String>,
}

impl Curation {
    fn filters_rap(&self, t: &Track) -> bool {
        self.exclude_rap
            && (self.rap_recordings.contains(&t.id)
                || crate::workout::rap_genre(t.genre.as_deref().unwrap_or_default()))
    }

    pub fn excludes_recording(&self, t: &Track) -> bool {
        self.excluded.contains(&t.id) || self.hidden.contains(&t.id) || self.filters_rap(t)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pick {
    pub group: String,
    pub artist: String,
    pub album: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub seconds: f64,
    pub duration: f64,
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Queue {
    pub ids: Vec<String>,
    pub position: Option<usize>,
    pub shuffled: bool,
    pub mode: String,
    pub bookmark: Option<Bookmark>,
}
pub struct QueueStep {
    pub id: String,
    pub index: usize,
    // A shuffled loop chooses its new order once, when it is staged.
    order: Option<Vec<String>>,
}
pub enum Upcoming {
    Stream,
    Direct,
    Skip,
}
impl Queue {
    pub fn upcoming(&self, limit: usize, classify: impl Fn(&str) -> Upcoming) -> Vec<QueueStep> {
        let mut queue = self.clone();
        let mut steps = Vec::new();
        for _ in 0..limit {
            let reshuffle = queue.shuffled
                && queue.mode == "All"
                && queue.position.is_some_and(|i| i + 1 == queue.ids.len());
            let Some(next) = queue.next(false) else { break };
            let Some(index) =
                queue.playable_from(next, |id| !matches!(classify(id), Upcoming::Skip))
            else {
                break;
            };
            let id = &queue.ids[index];
            if matches!(classify(id), Upcoming::Direct) {
                break;
            }
            steps.push(QueueStep {
                id: id.clone(),
                index,
                order: reshuffle.then(|| queue.ids.clone()),
            });
            queue.position = Some(index);
        }
        steps
    }
    pub fn follow(&mut self, step: &QueueStep) {
        if let Some(order) = &step.order {
            self.ids.clone_from(order)
        }
        self.position = Some(step.index);
        self.bookmark = None;
    }

    pub fn resume_point(&self) -> Option<&Bookmark> {
        let id = self.ids.get(self.position?)?;
        self.bookmark.as_ref().filter(|b| {
            &b.id == id
                && b.seconds.is_finite()
                && b.seconds > 0.
                && b.duration.is_finite()
                && (b.duration == 0. || b.seconds < b.duration)
        })
    }
    /// Walk the current order once, including the prefix only when the whole queue loops.
    pub fn playable_from(
        &self,
        start: usize,
        mut playable: impl FnMut(&str) -> bool,
    ) -> Option<usize> {
        if start >= self.ids.len() {
            return None;
        }
        let wrap = if self.mode == "All" { start } else { 0 };
        (start..self.ids.len())
            .chain(0..wrap)
            .find(|&i| playable(&self.ids[i]))
    }
    pub fn next(&mut self, manual: bool) -> Option<usize> {
        if self.ids.is_empty() {
            return None;
        }
        let Some(i) = self.position else {
            return Some(0);
        };
        if self.mode == "One song" && !manual {
            return Some(i);
        }
        if i + 1 < self.ids.len() {
            return Some(i + 1);
        }
        if self.mode != "All" {
            return None;
        }
        if self.shuffled {
            let last = self.ids[i].clone();
            self.ids.shuffle(&mut rand::rng());
            if self.ids[0] == last
                && let Some(j) = self.ids.iter().position(|s| s != &last)
            {
                self.ids.swap(0, j)
            }
        }
        Some(0)
    }
    pub fn insert(&mut self, ids: Vec<String>, next: bool) {
        let i = if next {
            self.position.map_or(0, |i| i + 1)
        } else {
            self.ids.len()
        };
        self.ids.splice(i..i, ids);
    }
    pub fn move_entry(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.ids.len() || to >= self.ids.len() {
            return false;
        }
        let entry = self.ids.remove(from);
        self.ids.insert(to, entry);
        self.position = self.position.map(|p| {
            if p == from {
                to
            } else if from < p && p <= to {
                p - 1
            } else if to <= p && p < from {
                p + 1
            } else {
                p
            }
        });
        true
    }
    pub fn remove(&mut self, i: usize) {
        if i < self.ids.len() && Some(i) != self.position {
            self.ids.remove(i);
            if let Some(p) = self.position.as_mut()
                && i < *p
            {
                *p -= 1
            }
        }
    }
}
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Page {
    Work,
    WorkTracks,
    Group(String),
    Album(String, String),
    Playlist(usize),
    All,
    Search,
    Hidden,
    Queue,
    Files,
}
#[derive(Default, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Work,
    Workout,
}
impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Work => "Work",
            Self::Workout => "Workout",
        }
    }
    pub fn curation_file(self) -> &'static str {
        match self {
            Self::Work => "curation.json",
            Self::Workout => "workout-curation.json",
        }
    }
}
#[derive(Default)]
pub struct Library {
    pub data: Index,
    pub ids: HashMap<String, usize>,
    pub albums: HashMap<(String, String), Vec<usize>>,
    pub picks: Vec<Pick>,
    pub c: Curation,
    pub replay: HashMap<(String, String), Vec<String>>,
    pub queue: Queue,
    terms: OnceCell<Vec<Box<str>>>,
    search_index: OnceCell<Vec<crate::search::Entry>>,
    work: HashSet<usize>,
    pub mode: Mode,
    other_picks: Vec<Pick>,
    other_curation: Curation,
    workout_rows: Vec<usize>,
    pub files: Vec<usize>,
}
impl Library {
    pub fn load() -> io::Result<Self> {
        let data: Index = read(&cache().join("library-v4.json"))?;
        let mut s = Self {
            data,
            ..Self::default()
        };
        for (i, t) in s.data.tracks.iter().enumerate() {
            s.ids.insert(t.id.clone(), i);
            s.albums
                .entry((t.album_artist.clone(), t.album.clone()))
                .or_default()
                .push(i);
        }
        for v in s.albums.values_mut() {
            v.sort_by_key(|&i| {
                let t = &s.data.tracks[i];
                (t.disc, t.number)
            })
        }
        for m in &s.data.playlists {
            if !fold(&m.name).contains("replay") {
                continue;
            }
            for id in &m.ids {
                if let Some(&i) = s.ids.get(id) {
                    let t = &s.data.tracks[i];
                    s.replay
                        .entry((t.album_artist.clone(), t.album.clone()))
                        .or_default()
                        .push(m.name.clone());
                }
            }
        }
        s.picks = optional("album-shelves.json")?.unwrap_or_else(|| {
            let mut scored: Vec<_> = s
                .replay
                .iter()
                .filter(|(a, _)| {
                    s.albums.get(*a).is_some_and(|v| {
                        v.iter().any(|&i| {
                            let genre = s.data.tracks[i]
                                .genre
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase();
                            ["ambient", "soundtrack", "electronic", "instrumental"]
                                .iter()
                                .any(|x| genre.contains(x))
                        })
                    })
                })
                .collect();
            scored.sort_by_key(|(k, v)| (std::cmp::Reverse(v.len()), (*k).clone()));
            scored
                .into_iter()
                .take(16)
                .map(|((artist, album), _)| Pick {
                    artist: artist.clone(),
                    album: album.clone(),
                    group: "Replay selections".into(),
                })
                .collect()
        });
        s.c = optional("curation.json")?.unwrap_or_else(|| {
            let mut c = Curation::default();
            for m in &s.data.playlists {
                let name = fold(&m.name);
                if ["work music", "soundtrack", "brown noise", "plastikman"]
                    .iter()
                    .any(|x| name.contains(x))
                {
                    c.playlists.insert(m.key().to_owned());
                }
            }
            c
        });
        let saved_workout = optional::<Curation>("workout-curation.json")?;
        let use_default_pins = saved_workout.is_none();
        s.other_curation = saved_workout.unwrap_or_default();
        let rotation = crate::workout::Rotation::build(&s.data, &s.ids, &s.other_curation);
        s.workout_rows = rotation.rows;
        let mut releases = HashSet::new();
        for shelf in &s.other_curation.shelves {
            for (artist, album) in &shelf.albums {
                if s.albums.contains_key(&(artist.clone(), album.clone()))
                    && releases.insert((artist.clone(), album.clone()))
                {
                    s.other_picks.push(Pick {
                        group: shelf.name.clone(),
                        artist: artist.clone(),
                        album: album.clone(),
                    });
                }
            }
        }
        let focused = s.other_curation.primary_shelf.as_ref().is_some_and(|name| {
            s.other_curation
                .shelves
                .iter()
                .any(|shelf| shelf.name == *name)
        });
        if !focused {
            s.other_picks.extend(
                rotation
                    .picks
                    .into_iter()
                    .filter(|p| !releases.contains(&(p.artist.clone(), p.album.clone()))),
            );
        }
        if use_default_pins {
            s.other_curation.playlists = rotation.playlists;
        }
        if optional::<Mode>("mode.json")? == Some(Mode::Workout) {
            s.switch_mode(Mode::Workout);
        }
        for t in optional::<Vec<Track>>("opened-files.json")?.unwrap_or_default() {
            if t.id.starts_with("file://") {
                s.add_file(t);
            }
        }
        let kept_files: Vec<_> =
            s.c.included
                .iter()
                .filter(|id| id.starts_with("file://") && !s.ids.contains_key(*id))
                .cloned()
                .collect();
        for id in kept_files {
            s.add_file(Track::loose(&id));
        }
        s.queue = optional("queue.json")?.unwrap_or_default();
        let old = std::mem::take(&mut s.queue.ids);
        let pos = s.queue.position.take();
        for (i, id) in old.into_iter().enumerate() {
            if !s.ids.contains_key(&id) && id.starts_with("file://") {
                s.add_file(Track::loose(&id));
            }
            if s.ids.contains_key(&id) && !s.c.hidden.contains(&id) {
                if Some(i) == pos {
                    s.queue.position = Some(s.queue.ids.len())
                };
                s.queue.ids.push(id)
            }
        }
        s.rebuild();
        Ok(s)
    }
    pub fn add_file(&mut self, t: Track) -> usize {
        if let Some(&i) = self.ids.get(&t.id) {
            if !self.files.contains(&i) {
                self.files.push(i)
            };
            return i;
        }
        let i = self.data.tracks.len();
        if let Some(index) = self.search_index.get_mut() {
            index.push(crate::search::Entry::new(&t));
        }
        if let Some(terms) = self.terms.get_mut() {
            terms.push(t.filter_text());
        }
        if !t.album.is_empty() {
            self.albums
                .entry((t.album_artist.clone(), t.album.clone()))
                .or_default()
                .push(i);
        }
        self.ids.insert(t.id.clone(), i);
        self.data.tracks.push(t);
        self.files.push(i);
        i
    }
    pub fn switch_mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        std::mem::swap(&mut self.picks, &mut self.other_picks);
        std::mem::swap(&mut self.c, &mut self.other_curation);
        self.mode = mode;
        self.rebuild();
    }
    pub fn rebuild(&mut self) {
        self.work.clear();
        if self.mode == Mode::Workout {
            self.work.extend(&self.workout_rows);
            for shelf in &self.c.shelves {
                self.work.extend(
                    shelf
                        .tracks
                        .iter()
                        .filter_map(|id| self.ids.get(id))
                        .copied(),
                );
                for release in &shelf.albums {
                    if let Some(rows) = self.albums.get(release) {
                        self.work.extend(rows);
                    }
                }
            }
        } else {
            for p in &self.picks {
                if let Some(rows) = self.albums.get(&(p.artist.clone(), p.album.clone())) {
                    self.work.extend(rows)
                }
            }
        }
        for m in &self.data.playlists {
            if !self.c.omit_playlists && self.c.playlists.contains(m.key()) {
                self.work
                    .extend(m.ids.iter().filter_map(|id| self.ids.get(id)))
            }
        }
        for (i, t) in self.data.tracks.iter().enumerate() {
            if self.c.included.contains(&t.id)
                || self.c.artists.contains(&t.artist)
                || (self.c.soundtrack_genre
                    && t.genre
                        .as_ref()
                        .is_some_and(|g| g.to_lowercase().contains("soundtrack")))
            {
                self.work.insert(i);
            }
            if self.c.excludes_recording(t) {
                self.work.remove(&i);
            }
        }
    }
    pub fn rows(&self, p: &Page, q: &str) -> Vec<usize> {
        if self.mode == Mode::Workout
            && matches!(p, Page::Work | Page::WorkTracks)
            && let Some(name) = &self.c.primary_shelf
            && self.c.shelves.iter().any(|shelf| shelf.name == *name)
        {
            return self.rows(&Page::Group(name.clone()), q);
        }
        let mut rows: Vec<usize> = match p {
            Page::Search => return self.search(q),
            Page::All | Page::Hidden | Page::Work | Page::WorkTracks => {
                (0..self.data.tracks.len()).collect()
            }
            Page::Playlist(_) if self.c.omit_playlists => Vec::new(),
            Page::Playlist(i) => self
                .data
                .playlists
                .get(*i)
                .into_iter()
                .flat_map(|m| m.ids.iter().filter_map(|id| self.ids.get(id)).copied())
                .collect(),
            Page::Queue => self
                .queue
                .ids
                .iter()
                .filter_map(|id| self.ids.get(id))
                .copied()
                .collect(),
            Page::Files => self.files.clone(),
            Page::Album(a, b) => self
                .albums
                .get(&(a.clone(), b.clone()))
                .cloned()
                .unwrap_or_default(),
            Page::Group(g) => {
                let mut tracks: Vec<_> = self
                    .picks
                    .iter()
                    .filter(|p| &p.group == g)
                    .filter_map(|p| self.albums.get(&(p.artist.clone(), p.album.clone())))
                    .flatten()
                    .copied()
                    .collect();
                if let Some(shelf) = self.c.shelves.iter().find(|s| &s.name == g) {
                    tracks.extend(
                        shelf
                            .tracks
                            .iter()
                            .filter_map(|id| self.ids.get(id))
                            .copied(),
                    );
                    let mut seen = HashSet::new();
                    tracks.retain(|i| seen.insert(*i));
                }
                tracks
            }
        };
        if self.mode == Mode::Workout && matches!(p, Page::Work | Page::WorkTracks) {
            let ranked: HashSet<_> = self.workout_rows.iter().copied().collect();
            rows.retain(|i| !ranked.contains(i));
            rows.splice(..0, self.workout_rows.iter().copied());
        }
        let query = fold(q);
        let words: Vec<_> = query.split_whitespace().collect();
        let terms = (!words.is_empty()).then(|| {
            self.terms
                .get_or_init(|| self.data.tracks.iter().map(Track::filter_text).collect())
        });
        rows.retain(|&i| {
            let id = &self.data.tracks[i].id;
            (if *p == Page::Hidden {
                self.c.hidden.contains(id)
            } else if *p == Page::Queue {
                true
            } else if matches!(p, Page::Work | Page::WorkTracks | Page::Group(_)) {
                self.work.contains(&i)
            } else if self.mode == Mode::Workout && matches!(p, Page::Album(_, _)) {
                !self.c.excludes_recording(&self.data.tracks[i])
            } else {
                !self.c.hidden.contains(id)
                    && (self.mode != Mode::Workout || !self.c.filters_rap(&self.data.tracks[i]))
            }) && terms.is_none_or(|terms| words.iter().all(|w| terms[i].contains(w)))
        });
        rows
    }
    fn search(&self, text: &str) -> Vec<usize> {
        let Some(query) = crate::search::Query::new(text) else {
            return Vec::new();
        };
        let mut matches: Vec<_> = self
            .search_index
            .get_or_init(|| {
                self.data
                    .tracks
                    .iter()
                    .map(crate::search::Entry::new)
                    .collect()
            })
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let score = query.score(entry)?;
                let t = &self.data.tracks[i];
                if self.c.hidden.contains(&t.id)
                    || (self.mode == Mode::Workout && self.c.filters_rap(t))
                {
                    return None;
                }
                Some((
                    std::cmp::Reverse((score, self.work.contains(&i), t.play_count)),
                    i,
                ))
            })
            .collect();
        const LIMIT: usize = 150;
        if matches.len() > LIMIT {
            matches.select_nth_unstable(LIMIT);
            matches.truncate(LIMIT);
        }
        matches.sort_unstable();
        matches.into_iter().map(|(_, i)| i).collect()
    }
    pub fn cover_id(&self, a: &str, b: &str) -> Option<&str> {
        self.albums
            .get(&(a.into(), b.into()))
            .and_then(|v| v.first())
            .map(|&i| self.data.tracks[i].id.as_str())
    }
    pub fn shelf_names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for shelf in &self.c.shelves {
            if shelf
                .tracks
                .iter()
                .any(|id| self.ids.get(id).is_some_and(|i| self.work.contains(i)))
            {
                names.push(shelf.name.as_str());
            }
        }
        for pick in &self.picks {
            if !names.contains(&pick.group.as_str())
                && self
                    .albums
                    .get(&(pick.artist.clone(), pick.album.clone()))
                    .is_some_and(|rows| rows.iter().any(|i| self.work.contains(i)))
            {
                names.push(&pick.group);
            }
        }
        names
    }

    pub fn shuffle_collections(&self, name: &str) -> Vec<(String, Page)> {
        let candidates: Vec<_> = if self.c.omit_playlists {
            self.shelf_names()
                .into_iter()
                .map(|s| (s.to_owned(), Page::Group(s.to_owned())))
                .collect()
        } else {
            self.data
                .playlists
                .iter()
                .enumerate()
                .map(|(i, m)| (m.name.clone(), Page::Playlist(i)))
                .collect()
        };
        let mut matches: Vec<_> = candidates
            .into_iter()
            .filter(|(label, _)| fold(label).contains(name))
            .collect();
        if matches.iter().any(|(label, _)| fold(label) == name) {
            matches.retain(|(label, _)| fold(label) == name);
        }
        matches
    }
    pub fn album_cards(&self, p: &Page) -> Vec<Pick> {
        self.picks
            .iter()
            .filter(|x| {
                (p == &Page::Work || matches!(p,Page::Group(g) if *g==x.group))
                    && self
                        .albums
                        .get(&(x.artist.clone(), x.album.clone()))
                        .is_some_and(|xs| xs.iter().any(|i| self.work.contains(i)))
            })
            .cloned()
            .collect()
    }
    pub fn name(&self, p: &Page) -> String {
        match p {
            Page::Work => format!("{} music", self.mode.name()),
            Page::WorkTracks => self
                .c
                .primary_shelf
                .clone()
                .unwrap_or_else(|| format!("{} tracks", self.mode.name())),
            Page::Group(g) => g.clone(),
            Page::Album(_, b) => b.clone(),
            Page::Playlist(i) => self.data.playlists[*i].name.clone(),
            Page::All => "All songs".into(),
            Page::Search => "Search".into(),
            Page::Hidden => "Hidden songs".into(),
            Page::Queue => "Queue".into(),
            Page::Files => "Opened files".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> Queue {
        Queue {
            ids: ["a", "b", "c"].map(String::from).to_vec(),
            position: Some(1),
            ..Default::default()
        }
    }

    #[test]
    fn resume_belongs_to_the_current_recording_and_survives_reordering() {
        let mut q: Queue = serde_json::from_str(r#"{"ids":["a","b"],"position":1}"#).unwrap();
        assert!(q.resume_point().is_none());
        q.bookmark = Some(Bookmark {
            id: "b".into(),
            seconds: 72.0,
            duration: 180.0,
        });
        q.remove(0);
        let mut restored: Queue = serde_json::from_slice(&serde_json::to_vec(&q).unwrap()).unwrap();
        assert_eq!(restored.resume_point().unwrap().seconds, 72.);
        restored.ids[0] = "c".into();
        assert!(restored.resume_point().is_none());
        restored.ids[0] = "b".into();
        restored.bookmark.as_mut().unwrap().seconds = 180.;
        assert!(restored.resume_point().is_none());
    }
    #[test]
    fn search_indexes_stay_lazy_and_include_later_imports() {
        let mut library = Library::default();
        let mut one = Track::loose("file:///one.wav");
        one.title = "Between Worlds".into();
        library.add_file(one);
        assert_eq!(library.rows(&Page::Files, ""), vec![0]);
        assert!(library.terms.get().is_none() && library.search_index.get().is_none());
        assert_eq!(library.rows(&Page::Search, "betwen wrlds"), vec![0]);
        assert_eq!(library.rows(&Page::Files, "BETWEEN"), vec![0]);

        let mut two = Track::loose("file:///two.wav");
        two.title = "Orphée".into();
        library.add_file(two);
        assert_eq!(library.rows(&Page::Search, "orphee"), vec![1]);
        assert_eq!(library.rows(&Page::Files, "orphee"), vec![1]);
    }
    #[test]
    fn unavailable_recordings_skip_duplicates_in_the_current_order() {
        let mut q = Queue {
            ids: ["gone", "gone", "live"].map(String::from).to_vec(),
            ..Default::default()
        };
        for mode in ["Off", "One song", "All"] {
            q.mode = mode.into();
            assert_eq!(q.playable_from(0, |id| id != "gone"), Some(2));
            assert_eq!(q.playable_from(0, |_| false), None);
        }
        q.ids.reverse();
        assert_eq!(q.playable_from(1, |id| id == "live"), Some(0));
        q.mode = "Off".into();
        assert_eq!(q.playable_from(1, |id| id == "live"), None);
    }
    #[test]
    fn repeat_one_applies_to_natural_end_and_all_wraps() {
        let mut q = queue();
        q.mode = "One song".into();
        assert_eq!(q.next(false), Some(1));
        assert_eq!(q.next(true), Some(2));
        q.position = Some(2);
        assert_eq!(q.next(true), None);
        q.mode = "All".into();
        assert_eq!(q.next(false), Some(0));
        q.shuffled = true;
        assert_eq!(q.next(false), Some(0));
        assert_ne!(q.ids[0], "c");
    }

    #[test]
    fn native_upcoming_follows_occurrences_and_stops_at_local_audio() {
        let mut q = Queue {
            ids: ["a", "gone", "b", "b", "file", "c"]
                .map(String::from)
                .to_vec(),
            position: Some(0),
            ..Default::default()
        };
        let classify = |id: &str| match id {
            "gone" => Upcoming::Skip,
            "file" => Upcoming::Direct,
            _ => Upcoming::Stream,
        };
        let plan = q.upcoming(12, classify);
        assert_eq!(plan.iter().map(|s| s.index).collect::<Vec<_>>(), [2, 3]);
        q.follow(&plan[1]);
        assert_eq!(q.position, Some(3));
        assert!(q.upcoming(12, classify).is_empty());
        q.insert(vec!["next".into()], true);
        assert_eq!(q.upcoming(12, classify)[0].id, "next");
        q.move_entry(6, 4);
        assert_eq!(q.upcoming(12, classify)[0].id, "c");
        q.mode = "One song".into();
        let repeats = q.upcoming(4, classify);
        assert_eq!(repeats.len(), 4);
        assert!(repeats.iter().all(|s| s.index == 3 && s.id == "b"));
    }

    #[test]
    fn native_shuffled_loop_commits_the_order_that_was_actually_played() {
        let mut q = queue();
        q.shuffled = true;
        q.mode = "All".into();
        q.position = Some(2);
        let plan = q.upcoming(8, |_| Upcoming::Stream);
        assert_eq!(plan.len(), 8);
        assert_ne!(plan[0].id, q.ids[2]);
        for step in &plan {
            q.follow(step);
            assert_eq!(q.ids[q.position.unwrap()], step.id);
        }
    }

    #[test]
    fn play_next_preserves_selection_and_duplicate_positions() {
        let mut q = queue();
        q.insert(vec!["c".into(), "a".into()], true);
        assert_eq!(q.ids, ["a", "b", "c", "a", "c"]);
        q.remove(1);
        q.remove(0);
        assert_eq!(q.position, Some(0));
        assert_eq!(q.ids, ["b", "c", "a", "c"]);
    }

    #[test]
    fn workout_shelves_filter_albums_search_and_shuffle_but_preserve_the_shared_queue() {
        let mut lib = Library {
            mode: Mode::Workout,
            ..Default::default()
        };
        lib.c = serde_json::from_str(r#"{"playlists":["gym"]}"#).unwrap();
        assert!(!lib.c.omit_playlists && !lib.c.exclude_rap && lib.c.shelves.is_empty());
        lib.c.omit_playlists = true;
        lib.c.exclude_rap = true;
        lib.c.rap_recordings.insert("crossover".into());
        let release = ("Producer".to_owned(), "Debut".to_owned());
        for (id, album, genre) in [
            ("cut", "Debut", "Drum & Bass"),
            ("verse", "Debut", "Trap / Hip-Hop"),
            ("remix", "Single", "Dance"),
            ("crossover", "Single", "Dance"),
            ("old-pin", "Other", "Trance"),
        ] {
            let mut t = Track::loose(id);
            t.album_artist = release.0.clone();
            t.album = album.into();
            t.genre = Some(genre.into());
            lib.add_file(t);
        }
        lib.c.shelves.push(Shelf {
            name: "Producer".into(),
            albums: vec![release.clone()],
            tracks: ["cut", "remix", "crossover"].map(String::from).to_vec(),
        });
        lib.picks.push(Pick {
            group: "Producer".into(),
            artist: release.0.clone(),
            album: release.1.clone(),
        });
        lib.data.playlists.push(Mix {
            name: "gym".into(),
            ids: vec!["old-pin".into()],
            persistent_key: None,
        });
        lib.queue.ids = vec!["verse".into(), "cut".into()];
        lib.rebuild();
        assert_eq!(lib.rows(&Page::WorkTracks, ""), [0, 2]);
        assert_eq!(lib.rows(&Page::Group("Producer".into()), ""), [0, 2]);
        assert_eq!(lib.rows(&Page::Album(release.0, release.1), ""), [0]);
        assert_eq!(lib.rows(&Page::All, ""), [0, 2, 4]);
        assert!(lib.rows(&Page::Playlist(0), "").is_empty());
        assert!(lib.shuffle_collections("gym").is_empty());
        assert_eq!(
            lib.shuffle_collections("produc"),
            [("Producer".to_owned(), Page::Group("Producer".to_owned()))]
        );
        lib.picks.clear();
        assert_eq!(lib.shelf_names(), ["Producer"]);
        lib.c.shelves.push(Shelf {
            name: "Workout mix".into(),
            albums: vec![],
            tracks: vec!["remix".into()],
        });
        lib.c.primary_shelf = Some("Workout mix".into());
        assert_eq!(lib.rows(&Page::Work, ""), [2]);
        assert_eq!(lib.rows(&Page::WorkTracks, ""), [2]);
        assert_eq!(lib.rows(&Page::Group("Producer".into()), ""), [0, 2]);
        assert_eq!(lib.rows(&Page::Queue, ""), [1, 0]);
        lib.switch_mode(Mode::Work);
        assert_eq!(lib.rows(&Page::All, ""), [0, 1, 2, 3, 4]);
        assert_eq!(lib.rows(&Page::Playlist(0), ""), [4]);
    }

    #[test]
    fn dragging_preserves_the_playing_occurrence_and_bookmark() {
        let mut q = Queue {
            ids: ["a", "a", "b", "c"].map(String::from).to_vec(),
            position: Some(1),
            bookmark: Some(Bookmark {
                id: "a".into(),
                seconds: 18.,
                duration: 90.,
            }),
            ..Default::default()
        };
        assert!(q.move_entry(1, 3));
        assert_eq!(q.position, Some(3));
        assert_eq!(q.ids, ["a", "b", "c", "a"]);
        assert!(q.move_entry(0, 3));
        assert_eq!(q.position, Some(2));
        assert_eq!(q.ids, ["b", "c", "a", "a"]);
        assert!(q.move_entry(3, 0));
        assert_eq!(q.position, Some(3));
        assert_eq!(q.resume_point().unwrap().seconds, 18.);
        assert!(!q.move_entry(7, 0));
        assert!(!q.move_entry(0, 0));
    }
    #[test]
    fn hidden_playing_row_preserves_queue_indices() {
        let mut lib = Library::default();
        for url in ["file:///a.flac", "file:///b.flac"] {
            lib.add_file(Track::loose(url));
            lib.queue.ids.push(url.to_owned());
        }
        lib.c.hidden.insert(lib.queue.ids[0].clone());
        assert_eq!(lib.rows(&Page::Queue, ""), [0, 1]);
        assert_eq!(lib.rows(&Page::All, ""), [1]);
    }
}
