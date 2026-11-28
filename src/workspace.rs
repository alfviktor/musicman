use crate::{audio, input, library::*};
use gpui::{prelude::*, *};
use rand::seq::SliceRandom;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};

#[derive(Clone)]
pub enum Action {
    SwitchMode(Mode),
    Play,
    Toggle,
    Next,
    Previous,
    Shuffle,
    Repeat,
    Enqueue(bool),
    Remove,
    Keep,
    Hide,
    Restore,
    Exclude,
    Pin,
    Open,
    Refresh,
    Match,
    Manage,
    Menu,
    Inspect,
    Back,
    WorkTracks,
    Equalizer,
    Preset(String),
    Band(usize, i8),
    NowPlaying,
}
pub enum Choice {
    Collection(Page),
    Track(usize, bool),
}
#[cfg(target_os = "ios")]
pub struct PhoneQueueDrag {
    pub from: usize,
    pub to: usize,
    pub id: String,
    pub count: usize,
    pub y: Pixels,
}
pub struct Workspace {
    pub lib: Library,
    pub page: Page,
    pub rows: Vec<usize>,
    pub selection: BTreeSet<usize>,
    pub anchor: usize,
    pub search: Entity<input::TextInput>,
    pub query: String,
    search_query: String,
    #[cfg(target_os = "ios")]
    pub queue_drag: Option<PhoneQueueDrag>,
    pub focus: FocusHandle,
    pub scroll: UniformListScrollHandle,
    pub pending: Option<(Queue, usize)>,
    unavailable: HashSet<String>,
    playback_id: u64,
    queue_revision: u64,
    stream_occurrence: u64,
    upcoming: Vec<QueueStep>,
    followed: usize,
    pub current: Option<usize>,
    pub playing: bool,
    #[cfg(target_os = "ios")]
    pub ratings: std::collections::HashMap<String, u8>,
    pub ended: bool,
    pub position: f64,
    pub duration: f64,
    pub output: String,
    pub source: String,
    pub active: String,
    pub matching: bool,
    pub can_match: bool,
    pub message: String,
    pub loading: bool,
    pub manage: bool,
    pub menu: bool,
    pub inspector: bool,
    pub show_eq: bool,
    pub now_view: bool,
    pub eq: crate::eq::Presets,
    pub eq_route: String,
    pub seek_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub deck: usize,
    pub choices: Vec<(String, Choice)>,
    pub choice_row: usize,
    pub choice_scroll: UniformListScrollHandle,
    pub back: Vec<Page>,
    requested: HashSet<String>,
    pub ready: HashSet<String>,
    #[cfg(target_os = "macos")]
    pub thumbnails: std::collections::HashMap<String, bool>,
}
impl Workspace {
    pub fn new(cx: &mut Context<Self>, receiver: async_channel::Receiver<Value>) -> Self {
        let search = cx.new(input::new);
        #[cfg(not(target_os = "ios"))]
        cx.observe(&search, |this, e, cx| {
            let text = e.read(cx).content.to_string();
            if text != this.query {
                if this.page == Page::Search {
                    this.search_query.clone_from(&text);
                }
                this.query = text;
                this.choices.clear();
                this.rebuild();
                cx.notify()
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(v) = receiver.recv().await {
                if this.update(cx, |s, cx| s.event(v, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let presets = crate::eq::Presets::load();
        let preset_error = presets.as_ref().err().map(|e| e.to_string());
        cx.on_app_quit(|s, _| {
            s.checkpoint();
            async {}
        })
        .detach();
        cx.on_release(|s, _| s.checkpoint()).detach();
        let mut s = Self {
            lib: Library::default(),
            page: Page::Work,
            rows: vec![],
            selection: BTreeSet::new(),
            anchor: 0,
            search,
            query: String::new(),
            search_query: String::new(),
            #[cfg(target_os = "ios")]
            queue_drag: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            pending: None,
            unavailable: HashSet::new(),
            playback_id: 0,
            queue_revision: 0,
            stream_occurrence: 0,
            upcoming: Vec::new(),
            followed: 0,
            current: None,
            playing: false,
            #[cfg(target_os = "ios")]
            ratings: Default::default(),
            ended: false,
            position: 0.,
            duration: 0.,
            output: String::new(),
            source: String::new(),
            active: String::new(),
            matching: false,
            can_match: false,
            message: preset_error.unwrap_or_default(),
            loading: true,
            manage: false,
            menu: false,
            inspector: false,
            show_eq: false,
            now_view: false,
            eq: presets.unwrap_or_default(),
            eq_route: String::new(),
            seek_bounds: Default::default(),
            deck: 0,
            choices: vec![],
            choice_row: 0,
            choice_scroll: UniformListScrollHandle::new(),
            back: vec![],
            requested: HashSet::new(),
            ready: HashSet::new(),
            #[cfg(target_os = "macos")]
            thumbnails: Default::default(),
        };
        audio::send("eq", json!(s.eq.gains()));
        if audio::library_cache_is_stale() {
            s.loading = true;
            audio::send("refresh", Value::Null);
        } else {
            s.load(cx);
        }
        audio::send("info", Value::Null);
        #[cfg(target_os = "ios")]
        audio::send("ratings", Value::Null);
        s
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        if !cache().join("library-v4.json").exists() {
            audio::send("refresh", Value::Null);
            return;
        }
        let load = cx.background_executor().spawn(async { Library::load() });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(mut l) => {
                        let old = s
                            .current
                            .and_then(|i| s.lib.data.tracks.get(i))
                            .map(|t| t.id.clone());
                        for &i in &s.lib.files {
                            l.add_file(s.lib.data.tracks[i].clone());
                        }
                        s.current = old.and_then(|id| l.ids.get(&id).copied());
                        s.lib = l;
                        #[cfg(target_os = "ios")]
                        if s.playback_id == 0
                            && s.pending.is_none()
                            && let Some(id) =
                                s.lib.queue.position.and_then(|i| s.lib.queue.ids.get(i))
                            && !s.lib.c.hidden.contains(id)
                            && let Some(track) = s.lib.ids.get(id).map(|&i| &s.lib.data.tracks[i])
                            && track.file.is_none()
                        {
                            audio::send("warm", json!(track));
                        }
                        s.stage_upcoming();
                        s.page = Page::Work;
                        s.back.clear();
                        s.rebuild();
                        s.request_covers();
                    }
                    Err(e) => s.message = format!("Library could not load: {e}"),
                };
                cx.notify()
            });
        })
        .detach()
    }
    fn event(&mut self, v: Value, cx: &mut Context<Self>) {
        let string = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        if v["playbackID"]
            .as_u64()
            .is_some_and(|id| id != self.playback_id)
        {
            return;
        }
        match v["kind"].as_str().unwrap_or("") {
            #[cfg(target_os = "ios")]
            "searchText" if self.page == Page::Search && !self.now_view => {
                self.query = string("query");
                self.search_query.clone_from(&self.query);
                self.message.clear();
                self.rebuild();
            }
            #[cfg(target_os = "ios")]
            "ratings" => {
                if let Ok(values) = serde_json::from_value(v["values"].clone()) {
                    self.ratings = values;
                }
            }
            #[cfg(target_os = "ios")]
            "rating" => {
                let id = string("id");
                if let Some(value @ 1..=5) = v["value"].as_u64() {
                    self.ratings.insert(id, value as u8);
                } else {
                    self.ratings.remove(&id);
                }
            }
            #[cfg(target_os = "ios")]
            "phoneQuery" => {
                let run = v["run"].as_bool().unwrap_or(false);
                if !run && matches!(self.page, Page::Work | Page::Queue) {
                    self.go(Page::All, cx);
                }
                self.query = string("query");
                self.choices.clear();
                self.rebuild();
                if run && !self.query.trim().is_empty() {
                    self.run(cx);
                }
            }
            #[cfg(target_os = "ios")]
            "checkpoint" => self.checkpoint(),
            #[cfg(target_os = "ios")]
            "remote" => match v["action"].as_str() {
                Some("next") => self.action(Action::Next, cx),
                Some("previous") => self.action(Action::Previous, cx),
                _ => (),
            },
            "library" => self.load(cx),
            "restage" if v["occurrence"].as_u64() == Some(self.stream_occurrence) => {
                self.stage_upcoming()
            }
            #[cfg(target_os = "macos")]
            "thumbnail" => {
                self.thumbnails.insert(string("id"), v["ready"] == true);
            }
            "cover" => {
                let id = string("id");
                #[cfg(target_os = "macos")]
                audio::send("thumbnails", json!([id]));
                self.ready.insert(id);
            }
            "files" => {
                if let Ok(files) = serde_json::from_value::<Vec<Track>>(v["tracks"].clone()) {
                    for t in files {
                        self.lib.add_file(t);
                    }
                    let files: Vec<_> = self
                        .lib
                        .files
                        .iter()
                        .map(|&i| &self.lib.data.tracks[i])
                        .collect();
                    let saved = save("opened-files.json", &files);
                    self.lib.rebuild();
                    self.go(Page::Files, cx);
                    if let Err(e) = saved {
                        self.message = e.to_string();
                    }
                }
            }
            "unavailable" => {
                let id = string("id");
                let attempt = if let Some((q, i)) = &self.pending {
                    if q.ids.get(*i) != Some(&id) {
                        return;
                    }
                    self.pending.take()
                } else {
                    self.lib
                        .queue
                        .position
                        .filter(|&i| {
                            self.current.is_some() && self.lib.queue.ids.get(i) == Some(&id)
                        })
                        .map(|i| (self.lib.queue.clone(), i))
                };
                if let Some((mut q, i)) = attempt {
                    self.unavailable.insert(id);
                    self.current = None;
                    self.playing = false;
                    self.ended = true;
                    self.position = 0.;
                    self.duration = 0.;
                    self.source.clear();
                    self.active.clear();
                    // A failed repeat-one item falls through to the following recording.
                    q.position = None;
                    self.start(q, i);
                }
            }
            "error" => {
                if v["action"] == "play" {
                    if let Some((mut queue, index)) = self.pending.take() {
                        queue.position = Some(index);
                        if queue.resume_point().is_none() {
                            queue.bookmark = None;
                        }
                        self.lib.queue = queue;
                        self.persist_queue();
                        if self.page == Page::Queue {
                            self.rebuild();
                        }
                    }
                    self.current = None;
                    self.ended = false;
                    self.playing = false;
                    self.source.clear();
                    self.active.clear();
                }
                if v["action"] == "refresh" {
                    self.loading = false
                }
                self.message = string("message");
            }
            "state" | "started" | "continued" | "ended" => {
                let continued = v["kind"] == "continued";
                let mut refill = false;
                if continued {
                    let serial = v["occurrence"].as_u64().unwrap_or_default();
                    if serial <= self.stream_occurrence || self.pending.is_some() {
                        return;
                    }
                    self.stream_occurrence = serial;
                    let step = v["step"].as_u64().unwrap_or(u64::MAX) as usize;
                    let id = string("id");
                    if v["backward"] == true {
                        let at = self.lib.queue.position.unwrap_or(0);
                        let indices = self
                            .lib
                            .queue
                            .ids
                            .iter()
                            .take(at)
                            .rposition(|track| track == &id)
                            .or_else(|| self.lib.queue.ids.iter().position(|track| track == &id));
                        if let Some(index) = indices {
                            self.lib.queue.position = Some(index);
                            self.lib.queue.bookmark = None;
                        } else {
                            self.start(self.lib.queue.clone(), at);
                            return;
                        }
                        refill = true;
                    } else if v["revision"].as_u64() == Some(self.queue_revision)
                        && step >= self.followed
                        && self.upcoming.get(step).is_some_and(|s| s.id == id)
                    {
                        for entry in &self.upcoming[self.followed..=step] {
                            self.lib.queue.follow(entry)
                        }
                        self.followed = step + 1;
                        refill = self.upcoming.len() - self.followed <= 3;
                    } else if let Some(step) =
                        self.upcoming.get(self.followed).filter(|s| s.id == id)
                    {
                        // A queue edit crossed an already audible native transition.
                        self.lib.queue.follow(step);
                        self.followed += 1;
                        refill = true;
                    } else {
                        // MusicKit advanced just before an edit. Apply the edited queue's successor.
                        self.ended = true;
                        self.advance(false);
                        if self.pending.is_none() {
                            audio::send("endStream", json!(self.playback_id));
                            self.playing = false;
                        }
                        cx.notify();
                        return;
                    }
                    self.persist_queue();
                } else if v["kind"] == "state"
                    && self.pending.is_none()
                    && v["occurrence"]
                        .as_u64()
                        .is_some_and(|serial| serial != self.stream_occurrence)
                {
                    return;
                }
                if v["kind"] == "ended" && (self.pending.is_some() || self.ended) {
                    return;
                }
                let was_playing = self.playing;
                self.playing = v["playing"].as_bool().unwrap_or(false);
                self.can_match = v["canMatch"].as_bool().unwrap_or(false);
                let previous_matching = self.matching;
                self.matching = v["matching"].as_bool().unwrap_or(false);
                if previous_matching != self.matching && v["kind"] == "state" && v["stream"] == true
                {
                    self.stage_upcoming();
                }
                self.position = v["position"].as_f64().unwrap_or(0.);
                self.duration = v["duration"].as_f64().unwrap_or(0.);
                self.source = string("source");
                self.active = string("active");
                self.output = string("output");
                self.eq_route = string("eqRoute");
                if v["kind"] == "started" || continued {
                    if let Some((mut q, i)) = self.pending.take() {
                        q.position = Some(i);
                        q.bookmark = None;
                        self.lib.queue = q;
                        self.persist_queue();
                    }
                    self.current = self.lib.ids.get(&string("id")).copied();
                    self.ended = false;
                    if (v["kind"] == "started" || refill) && v["stream"] == true {
                        self.stage_upcoming();
                    }
                    if self.page == Page::Queue {
                        self.rebuild()
                    }
                    self.request_covers();
                }
                if v["kind"] == "state"
                    && ((was_playing && !self.playing)
                        || (cfg!(target_os = "ios")
                            && self.playing
                            && (self.position as u64).is_multiple_of(5)))
                {
                    self.checkpoint();
                }
                if v["kind"] == "ended" {
                    self.ended = true;
                    self.checkpoint();
                    self.advance(false)
                }
            }
            _ => (),
        }
        cx.notify()
    }
    pub fn rebuild(&mut self) {
        self.rows = self.lib.rows(
            &self.page,
            if self.page == Page::Queue {
                ""
            } else {
                &self.query
            },
        );
        self.selection.clear();
        self.anchor = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
    pub fn selected(&self) -> Option<usize> {
        self.selection
            .first()
            .and_then(|r| self.rows.get(*r))
            .copied()
    }
    pub fn select(&mut self, row: usize, range: bool, extend: bool) {
        if row >= self.rows.len() {
            return;
        }
        if range {
            self.selection = (self.anchor.min(row)..=self.anchor.max(row)).collect()
        } else if extend {
            if !self.selection.remove(&row) {
                self.selection.insert(row);
            }
            self.anchor = row
        } else {
            self.selection = BTreeSet::from([row]);
            self.anchor = row
        }
        self.request_covers()
    }
    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        self.now_view = false;
        if self.page != page {
            self.back.push(self.page.clone());
            self.page = page
        }
        #[cfg(target_os = "ios")]
        {
            self.queue_drag = None;
        }
        self.query = if self.page == Page::Search {
            self.search_query.clone()
        } else {
            String::new()
        };
        self.search.update(cx, |i, cx| {
            i.set_query(&self.query, self.page == Page::Search);
            cx.notify()
        });
        self.message.clear();
        self.choices.clear();
        self.deck = 0;
        self.menu = false;
        self.rebuild();
        self.request_covers();
        cx.notify()
    }
    fn checkpoint(&mut self) {
        let Some(track) = self.current.and_then(|i| self.lib.data.tracks.get(i)) else {
            return;
        };
        if self.pending.is_some()
            || self
                .lib
                .queue
                .position
                .and_then(|i| self.lib.queue.ids.get(i))
                != Some(&track.id)
        {
            return;
        }
        let duration = if self.duration > 0. {
            self.duration
        } else {
            track.seconds
        };
        let point =
            (!self.ended && self.position > 0. && (duration <= 0. || self.position < duration))
                .then(|| Bookmark {
                    id: track.id.clone(),
                    seconds: self.position,
                    duration,
                });
        if self.lib.queue.bookmark != point {
            self.lib.queue.bookmark = point;
            self.persist_queue();
        }
    }
    fn persist_queue(&mut self) {
        if let Err(e) = save("queue.json", &self.lib.queue) {
            self.message = e.to_string()
        }
    }
    fn stage_upcoming(&mut self) {
        if self.pending.is_some() || self.ended || self.current.is_none() {
            return;
        }
        let lib = &self.lib;
        let limit = if cfg!(target_os = "macos") { 2 } else { 12 };
        let steps = lib.queue.upcoming(limit, |id| {
            let Some(&i) = lib.ids.get(id) else {
                return Upcoming::Skip;
            };
            if lib.c.hidden.contains(id) || self.unavailable.contains(id) {
                return Upcoming::Skip;
            }
            if lib.data.tracks[i].file.is_some() {
                Upcoming::Direct
            } else {
                Upcoming::Stream
            }
        });
        self.queue_revision += 1;
        let tracks: Vec<_> = steps
            .iter()
            .map(|s| &lib.data.tracks[lib.ids[&s.id]])
            .collect();
        audio::send(
            "upcoming",
            json!({
                "playbackID": self.playback_id, "revision": self.queue_revision,
                "origin": self.stream_occurrence, "mode": lib.mode.name(), "tracks": tracks,
            }),
        );
        self.upcoming = steps;
        self.followed = 0;
    }
    fn queue_edited(&mut self) {
        self.persist_queue();
        self.stage_upcoming();
    }
    fn persist_curation(&mut self) {
        if let Err(e) = save(self.lib.mode.curation_file(), &self.lib.c) {
            self.message = e.to_string()
        }
        self.lib.rebuild();
        self.rebuild()
    }
    pub fn request_covers(&mut self) {
        let cards = self.lib.album_cards(&self.page);
        let mut counts = std::collections::HashMap::new();
        let mut ids: Vec<String> = cards
            .iter()
            .enumerate()
            .filter(|(i, pick)| {
                if self.page == Page::Work {
                    let count = counts.entry(&pick.group).or_insert(0);
                    *count += 1;
                    cfg!(target_os = "ios") || *count <= 3
                } else {
                    (*i >= self.deck) && (*i < self.deck + 5)
                }
            })
            .map(|(_, pick)| pick)
            .filter_map(|p| self.lib.cover_id(&p.artist, &p.album).map(str::to_owned))
            .collect();
        if let Page::Album(a, b) = &self.page
            && let Some(id) = self.lib.cover_id(a, b)
        {
            ids.push(id.into())
        }
        let queued = self
            .lib
            .queue
            .position
            .and_then(|p| self.lib.queue.ids.get(p))
            .and_then(|id| self.lib.ids.get(id))
            .copied();
        for i in [self.current, self.selected(), queued]
            .into_iter()
            .flatten()
        {
            let t = &self.lib.data.tracks[i];
            ids.push(
                self.lib
                    .cover_id(&t.album_artist, &t.album)
                    .unwrap_or(&t.id)
                    .into(),
            )
        }
        let mut missing = vec![];
        #[cfg(target_os = "macos")]
        let mut previews = vec![];
        for id in ids {
            if self.requested.insert(id.clone()) {
                if cover_path(&id).is_file() {
                    #[cfg(target_os = "macos")]
                    if [112, 336]
                        .into_iter()
                        .all(|px| thumbnail_path(&id, px).is_file())
                    {
                        self.thumbnails.insert(id.clone(), true);
                    } else {
                        previews.push(id.clone());
                    }
                    self.ready.insert(id);
                } else {
                    missing.push(id)
                }
            }
        }
        #[cfg(target_os = "macos")]
        if !previews.is_empty() {
            audio::send("thumbnails", json!(previews));
        }
        if !missing.is_empty() {
            audio::send("covers", json!(missing))
        }
    }
    fn start(&mut self, q: Queue, i: usize) {
        self.start_at(q, i, 0., false);
    }
    fn start_at(&mut self, q: Queue, requested: usize, offset: f64, skipped: bool) {
        if self.pending.is_some() {
            return;
        }
        let Some(i) = q.playable_from(requested, |id| {
            self.lib.ids.contains_key(id)
                && !self.lib.c.hidden.contains(id)
                && !self.unavailable.contains(id)
        }) else {
            if self.ended {
                self.lib.queue = q;
                self.persist_queue();
                if self.page == Page::Queue {
                    self.rebuild();
                }
            }
            return;
        };
        let idx = self.lib.ids[&q.ids[i]];
        self.message.clear();
        let mut request = json!(self.lib.data.tracks[idx]);
        self.playback_id += 1;
        self.stream_occurrence = 0;
        self.upcoming.clear();
        self.followed = 0;
        request["playbackID"] = json!(self.playback_id);
        request["mode"] = json!(self.lib.mode.name());
        if skipped {
            request["transition"] = json!("skipped");
        }
        if i == requested && offset > 0. {
            request["startAt"] = json!(offset);
        }
        audio::send("play", request);
        self.pending = Some((q, i));
    }
    pub fn play_row(&mut self, r: usize) {
        if self.page == Page::Hidden || r >= self.rows.len() {
            return;
        }
        self.unavailable.clear();
        let q = if self.page == Page::Queue {
            self.lib.queue.clone()
        } else {
            Queue {
                ids: self
                    .rows
                    .iter()
                    .map(|&i| self.lib.data.tracks[i].id.clone())
                    .collect(),
                mode: self.lib.queue.mode.clone(),
                ..Default::default()
            }
        };
        self.start(q, r)
    }
    fn advance(&mut self, manual: bool) {
        let mut q = self.lib.queue.clone();
        if let Some(i) = q.next(manual) {
            self.start_at(q, i, 0., manual)
        }
    }
    pub fn move_queue_entry(
        &mut self,
        from: usize,
        to: usize,
        id: &str,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Queue
            || self.pending.is_some()
            || self.lib.queue.ids.len() != count
            || self.lib.queue.ids.get(from).map(String::as_str) != Some(id)
        {
            return;
        }
        if self.lib.queue.move_entry(from, to) {
            self.rows = self.lib.rows(&Page::Queue, "");
            self.select(to, false, false);
            self.queue_edited();
            cx.notify();
        }
    }
    pub fn add(&mut self, tracks: Vec<usize>, next: bool) {
        let ids: Vec<_> = tracks
            .iter()
            .map(|&i| &self.lib.data.tracks[i].id)
            .filter(|s| !self.lib.c.hidden.contains(*s))
            .cloned()
            .collect();
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        self.message = if n == 1 {
            format!(
                "{} · {}",
                if next { "Up next" } else { "Queued" },
                self.lib.data.tracks[tracks[0]].title
            )
        } else {
            format!("{} · {n} tracks", if next { "Up next" } else { "Queued" })
        };
        if let Some((q, current)) = self.pending.as_mut() {
            // The in-flight queue becomes authoritative when the native player confirms start.
            let at = if next { *current + 1 } else { q.ids.len() };
            q.ids.splice(at..at, ids);
        } else {
            self.lib.queue.insert(ids, next);
            self.queue_edited();
        }
        if self.page == Page::Queue {
            self.rebuild()
        }
    }
    pub fn action(&mut self, a: Action, cx: &mut Context<Self>) {
        use self::Action::*;
        let seq: Vec<_> = self
            .selection
            .iter()
            .filter_map(|r| self.rows.get(*r).copied())
            .collect();
        if self.pending.is_some()
            && matches!(
                a,
                Play | Toggle
                    | Next
                    | Previous
                    | Shuffle
                    | Repeat
                    | Enqueue(_)
                    | Remove
                    | Keep
                    | Hide
                    | Restore
                    | Exclude
                    | Refresh
            )
        {
            return;
        }
        if !matches!(a, Menu) {
            self.menu = false
        }
        match a {
            SwitchMode(mode) => {
                if self.loading || self.lib.mode == mode {
                    return;
                }
                if let Err(e) = save("mode.json", &mode) {
                    self.message = e.to_string();
                    cx.notify();
                    return;
                }
                let was_in_player = self.now_view;
                self.lib.switch_mode(mode);
                self.stage_upcoming();
                self.go(Page::Work, cx);
                self.now_view = was_in_player;
                self.back.clear();
            }
            Play => self.play_row(self.selection.first().copied().unwrap_or(0)),
            Toggle => {
                if self.current.is_some() && !self.ended {
                    audio::send("toggle", Value::Null)
                } else if !self.lib.queue.ids.is_empty() {
                    self.unavailable.clear();
                    let offset = self.lib.queue.resume_point().map_or(0., |b| b.seconds);
                    self.start_at(
                        self.lib.queue.clone(),
                        self.lib.queue.position.unwrap_or(0),
                        offset,
                        false,
                    )
                } else if !seq.is_empty() {
                    self.action(Play, cx)
                }
            }
            Shuffle => {
                if !self.rows.is_empty() && self.page != Page::Hidden {
                    self.unavailable.clear();
                    let mut ids: Vec<_> = self
                        .rows
                        .iter()
                        .map(|&i| self.lib.data.tracks[i].id.clone())
                        .collect();
                    ids.shuffle(&mut rand::rng());
                    self.start(
                        Queue {
                            ids,
                            shuffled: true,
                            mode: "All".into(),
                            position: None,
                            bookmark: None,
                        },
                        0,
                    )
                }
            }
            Next => self.advance(true),
            Previous => {
                if let Some(i) = self.lib.queue.position {
                    self.start(self.lib.queue.clone(), i.saturating_sub(1))
                }
            }
            Repeat => {
                self.lib.queue.mode = match self.lib.queue.mode.as_str() {
                    "Off" | "" => "One song",
                    "One song" => "All",
                    _ => "Off",
                }
                .into();
                self.queue_edited()
            }
            Enqueue(next) => self.add(seq, next),
            Remove => {
                if self.page == Page::Queue {
                    for i in self.selection.iter().rev().copied() {
                        self.lib.queue.remove(i)
                    }
                    self.queue_edited();
                    self.rebuild()
                }
            }
            Keep | Hide | Restore | Exclude => {
                for i in seq {
                    let id = self.lib.data.tracks[i].id.clone();
                    let c = &mut self.lib.c;
                    match a {
                        Keep => {
                            c.excluded.remove(&id);
                            c.included.insert(id);
                        }
                        Hide => {
                            c.hidden.insert(id.clone());
                            for n in (0..self.lib.queue.ids.len()).rev() {
                                if self.lib.queue.ids[n] == id {
                                    self.lib.queue.remove(n)
                                }
                            }
                        }
                        Restore => {
                            c.hidden.remove(&id);
                        }
                        _ => {
                            c.included.remove(&id);
                            c.excluded.insert(id);
                        }
                    }
                }
                self.persist_curation();
                if matches!(a, Hide) {
                    self.queue_edited()
                } else if matches!(a, Restore) {
                    self.stage_upcoming()
                }
            }
            Pin => {
                if let Page::Playlist(i) = self.page {
                    let key = self.lib.data.playlists[i].key().to_owned();
                    if !self.lib.c.playlists.remove(&key) {
                        self.lib.c.playlists.insert(key);
                    }
                    self.persist_curation()
                }
            }
            Open => audio::send("open", Value::Null),
            Refresh => {
                if !self.loading {
                    self.loading = true;
                    audio::send("refresh", Value::Null)
                }
            }
            Equalizer => {
                self.show_eq = !self.show_eq;
                if cfg!(target_os = "ios") {
                    self.inspector = false;
                }
            }
            NowPlaying => {
                self.now_view = !self.now_view;
                self.request_covers();
            }
            Preset(name) => {
                self.eq.selected = name;
                self.apply_eq();
            }
            Band(band, delta) => {
                self.eq.edit(band, delta);
                self.apply_eq();
            }
            Match => audio::send("rate", json!(!self.matching)),
            Manage => {
                self.manage = !self.manage;
                self.go(if self.manage { Page::All } else { Page::Work }, cx)
            }
            Menu => self.menu = !self.menu,
            Inspect => {
                self.inspector = !self.inspector;
                if cfg!(target_os = "ios") {
                    self.show_eq = false;
                }
                self.request_covers()
            }
            Back => {
                if let Some(p) = self.back.pop() {
                    let hist = std::mem::take(&mut self.back);
                    self.go(p, cx);
                    self.back = hist
                }
            }
            WorkTracks => self.go(Page::WorkTracks, cx),
        }
        cx.notify()
    }
    pub fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.choices.len() {
            return;
        }
        let (_, choice) = self.choices.remove(i);
        self.choices.clear();
        match choice {
            Choice::Collection(page) => {
                self.go(page, cx);
                self.action(Action::Shuffle, cx)
            }
            Choice::Track(t, n) => {
                self.go(self.page.clone(), cx);
                self.add(vec![t], n);
            }
        }
        cx.notify()
    }
    fn apply_eq(&mut self) {
        if let Err(e) = self.eq.save() {
            self.message = e.to_string();
        }
        audio::send("eq", json!(self.eq.gains()));
    }
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let s = fold(self.query.trim());
        self.choice_row = 0;
        self.choice_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.choices.clear();
        if let Some(name) = s.strip_prefix("save eq ") {
            if self.eq.save_as(name.trim()) {
                self.go(self.page.clone(), cx);
                self.show_eq = true;
                self.apply_eq();
            } else {
                self.message =
                    "Choose a preset name of 1–32 characters. Off, Focus and Custom are reserved."
                        .into();
            }
            cx.notify();
            return;
        } else if let Some(name) = s.strip_prefix("eq ") {
            if self.eq.names().any(|n| n == name) {
                self.go(self.page.clone(), cx);
                self.show_eq = true;
                self.eq.selected = name.into();
                self.apply_eq();
            } else {
                self.message = "Unknown equalizer preset.".into();
            }
            cx.notify();
            return;
        }
        if let Some(name) = s
            .strip_suffix(" playlist on shuffle loop")
            .or_else(|| s.strip_suffix(" on shuffle loop"))
        {
            let name = name.trim_start_matches("play ").trim();
            self.choices = self
                .lib
                .shuffle_collections(name)
                .into_iter()
                .map(|(label, page)| (label, Choice::Collection(page)))
                .collect();
        } else if let Some((term, next)) =
            s.strip_prefix("play next ").map(|x| (x, true)).or_else(|| {
                s.strip_prefix("add ")
                    .and_then(|x| x.strip_suffix(" to queue"))
                    .map(|x| (x, false))
            })
        {
            let (title, artist) = term.split_once(" by ").unwrap_or((term, ""));
            let hits = self.lib.rows(&Page::All, &format!("{title} {artist}"));
            let exact = hits
                .iter()
                .any(|&i| fold(&self.lib.data.tracks[i].title) == title);
            self.choices = hits
                .into_iter()
                .filter(|&i| !exact || fold(&self.lib.data.tracks[i].title) == title)
                .map(|i| {
                    let t = &self.lib.data.tracks[i];
                    (
                        format!("{} · {} · {}", t.title, t.artist, t.album),
                        Choice::Track(i, next),
                    )
                })
                .collect();
        } else if [
            "repeat this song",
            "repeat one",
            "loop queue",
            "repeat all",
            "repeat off",
        ]
        .contains(&s.as_str())
        {
            self.lib.queue.mode = match s.as_str() {
                "loop queue" | "repeat all" => "All",
                "repeat off" => "Off",
                _ => "One song",
            }
            .into();
            self.queue_edited();
            self.go(self.page.clone(), cx);
            return;
        } else if s == "show queue" {
            self.go(Page::Queue, cx);
            return;
        } else {
            return;
        }
        if self.choices.len() == 1 {
            self.choose(0, cx)
        } else {
            self.message = if self.choices.is_empty() {
                "No match in this library."
            } else {
                "Choose a match"
            }
            .into()
        }
        cx.notify()
    }
}
