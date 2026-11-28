use super::*;

unsafe extern "C" {
    fn pw_library_search_field(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        workout: bool,
        query: *const std::ffi::c_char,
    );
}

fn pane(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(12.))
}
fn heading(title: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::BOLD)
        .text_size(px(24.))
        .text_color(color(TEXT))
        .child(title.into())
}
fn touch_key(id: impl Into<ElementId>, title: impl Into<SharedString>, lit: bool) -> Stateful<Div> {
    let title = title.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(title.clone())
        .h(px(50.))
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(color(RAIL))
        .bg(keycap(lit))
        .text_color(rgb(BG))
        .font_weight(FontWeight::BOLD)
        .text_size(px(15.))
        .child(title)
}

impl Workspace {
    fn phone_action(
        &self,
        id: &'static str,
        title: impl Into<SharedString>,
        action: Action,
        lit: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        touch_key(id, title, lit)
            .on_click(cx.listener(move |s, _, _, cx| s.action(action.clone(), cx)))
    }
    fn source_keys(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().gap(px(6.)).flex_none();
        for (title, method) in [("Apple Music", "authorize"), ("Import files", "open")] {
            row = row.child(touch_key(method, title, false).on_click(
                cx.listener(move |_, _, _, _| crate::audio::send(method, serde_json::Value::Null)),
            ));
        }
        row
    }
    fn sleeve(&self, id: Option<&str>, side: f32) -> Div {
        if let Some(id) = id.filter(|id| self.ready.contains(*id)) {
            return self.art(Some(id), side);
        }
        // A blank record sleeve is a visual fallback, with no decorative playback controls.
        let mut disc = div()
            .size(px(side * 0.26))
            .rounded_full()
            .bg(color(ACCENT))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px((side * 0.033).max(3.)))
                    .rounded_full()
                    .bg(rgb(BG)),
            );
        for ratio in [0.4, 0.49, 0.58, 0.68, 0.78, 0.86] {
            disc = div()
                .size(px(side * ratio))
                .rounded_full()
                .bg(rgb(0x172631))
                .border_1()
                .border_color(rgb(0x364751))
                .flex()
                .items_center()
                .justify_center()
                .child(disc);
        }
        div()
            .size(px(side))
            .flex_none()
            .bg(finish(TITLE, SIDE))
            .flex()
            .items_center()
            .justify_center()
            .child(disc)
    }
    fn destination(
        &self,
        id: impl Into<ElementId>,
        title: String,
        detail: String,
        dest: Page,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(63.))
            .flex_none()
            .px(px(14.))
            .flex()
            .gap(px(8.))
            .items_center()
            .bg(color(SIDE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(18.)).truncate().child(title))
                    .when(!detail.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(14.))
                                .text_color(color(DIM))
                                .truncate()
                                .child(detail),
                        )
                    }),
            )
            .child(div().text_color(color(PHOSPHOR)).child("›"))
            .on_click(cx.listener(move |s, _, _, cx| s.go(dest.clone(), cx)))
    }
    fn phone_home(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut feed = pane("phone-home").child(heading(self.lib.name(&Page::Work)));
        if self.lib.data.tracks.is_empty() {
            return feed
                .child(
                    div()
                        .p(px(18.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .bg(finish(STATUS, GLASS))
                        .child(rack::faceplate("MUSICMAN"))
                        .child(div().flex().justify_center().child(self.sleeve(None, 175.)))
                        .child(div().text_size(px(19.)).child(if self.loading {
                            "Reading library…"
                        } else {
                            "Connect your library or import audio from Files."
                        })),
                )
                .child(self.source_keys(cx));
        }
        feed = feed.child(self.phone_search(cx));
        if let Some(t) = self.display_track() {
            feed = feed.child(
                div()
                    .id("resume-rack")
                    .min_h(px(94.))
                    .flex_none()
                    .p(px(10.))
                    .gap(px(12.))
                    .flex()
                    .items_center()
                    .bg(finish(STATUS, GLASS))
                    .child(
                        self.sleeve(
                            Some(
                                self.lib
                                    .cover_id(&t.album_artist, &t.album)
                                    .unwrap_or(&t.id),
                            ),
                            76.,
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(caption(if self.playing {
                                "NOW PLAYING"
                            } else {
                                "CURRENT TRACK"
                            }))
                            .child(
                                div()
                                    .text_size(px(21.))
                                    .text_color(color(PHOSPHOR))
                                    .truncate()
                                    .child(t.title.clone()),
                            )
                            .child(div().truncate().child(t.artist.clone())),
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.now_view = true;
                        s.request_covers();
                        cx.notify();
                    })),
            );
        }
        feed = feed.child(self.destination(
            "mode-tracks",
            self.lib.name(&Page::WorkTracks),
            format!("{} tracks", self.rows.len()),
            Page::WorkTracks,
            cx,
        ));
        let mut group = String::new();
        let cards = self.lib.album_cards(&Page::Work);
        for (i, name) in self
            .lib
            .shelf_names()
            .into_iter()
            .filter(|name| {
                self.lib.c.primary_shelf.as_deref() != Some(*name)
                    && !cards.iter().any(|p| p.group == *name)
            })
            .enumerate()
        {
            feed = feed.child(self.destination(
                ("phone-tracks-only", i),
                name.to_owned(),
                "Browse tracks".into(),
                Page::Group(name.to_owned()),
                cx,
            ));
        }
        for (i, p) in cards.into_iter().enumerate() {
            if group != p.group {
                group = p.group.clone();
                if self.lib.c.shelves.iter().any(|s| s.name == group) {
                    feed = feed.child(self.destination(
                        ("phone-shelf", i),
                        group.clone(),
                        "Browse tracks".into(),
                        Page::Group(group.clone()),
                        cx,
                    ));
                } else {
                    feed = feed.child(rack::faceplate(&group.to_uppercase()));
                }
            }
            let dest = Page::Album(p.artist.clone(), p.album.clone());
            feed = feed.child(
                div()
                    .id(("feed-release", i))
                    .flex_none()
                    .p(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(15.))
                    .bg(color(SIDE))
                    .child(self.sleeve(self.lib.cover_id(&p.artist, &p.album), 82.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(
                                div()
                                    .text_size(px(19.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(color(PHOSPHOR))
                                    .child(short_title(&p.album)),
                            )
                            .child(div().text_size(px(15.)).child(p.artist)),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| s.go(dest.clone(), cx))),
            );
        }
        feed = feed
            .child(rack::faceplate("LIBRARY"))
            .child(self.destination(
                "all-tracks",
                "All songs".into(),
                format!("{} tracks", self.lib.data.tracks.len()),
                Page::All,
                cx,
            ))
            .child(self.destination(
                "opened-files",
                "Imported files".into(),
                format!("{} files", self.lib.files.len()),
                Page::Files,
                cx,
            ));
        if !self.lib.data.tracks.is_empty() {
            feed = feed.child(self.source_keys(cx));
        }
        if !self.lib.c.hidden.is_empty() {
            feed = feed.child(self.destination(
                "hidden",
                "Hidden songs".into(),
                String::new(),
                Page::Hidden,
                cx,
            ));
        }
        if self.lib.c.omit_playlists {
            return feed;
        }
        if !self.lib.data.playlists.is_empty() {
            feed = feed.child(rack::faceplate("PLAYLISTS"));
        }
        for (i, m) in self
            .lib
            .data
            .playlists
            .iter()
            .enumerate()
            .filter(|(_, m)| self.manage || self.lib.c.playlists.contains(m.key()))
        {
            feed = feed.child(self.destination(
                ("mix", i),
                m.name.clone(),
                format!("{} tracks", m.ids.len()),
                Page::Playlist(i),
                cx,
            ));
        }
        if !self.lib.data.playlists.is_empty() {
            feed = feed.child(
                touch_key(
                    "show-playlists",
                    if self.manage {
                        "Show pinned playlists"
                    } else {
                        "Show all playlists"
                    },
                    false,
                )
                .flex_none()
                .on_click(cx.listener(|s, _, _, cx| {
                    s.manage = !s.manage;
                    cx.notify();
                })),
            );
        }
        feed
    }
    fn phone_search(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let title = if self.query.is_empty() {
            "› Find music or enter a command…".to_string()
        } else {
            format!("› {}", self.query)
        };
        div()
            .id("phone-search")
            .h(px(50.))
            .w_full()
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .overflow_hidden()
            .bg(color(GLASS))
            .text_color(color(PHOSPHOR))
            .child(div().truncate().child(title))
            .on_click(cx.listener(|s, _, _, _| {
                crate::audio::send(
                    "prompt",
                    serde_json::json!({
                        "query": s.query, "workout": s.lib.mode == Mode::Workout
                    }),
                );
            }))
    }
    fn phone_tracks(&self, cx: &mut Context<Self>) -> Div {
        let mut content = div().min_h_0().flex_1().flex().flex_col().child(
            div()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .when(
                            !self.back.is_empty()
                                && !matches!(self.page, Page::Queue | Page::Search),
                            |d| {
                                d.child(self.button(
                                    "phone-back",
                                    "‹ Back",
                                    Action::Back,
                                    false,
                                    cx,
                                ))
                            },
                        )
                        .child(heading(self.lib.name(&self.page))),
                )
                .when(self.page == Page::Search, |d| {
                    let workout = self.lib.mode == Mode::Workout;
                    let query =
                        std::ffi::CString::new(self.query.replace('\0', "")).unwrap_or_default();
                    d.child(
                        div()
                            .w_full()
                            .h(px(48.))
                            .border_1()
                            .border_color(color(EDGE))
                            .bg(color(GLASS))
                            .px(px(10.))
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, _, _| unsafe {
                                        pw_library_search_field(
                                            bounds.origin.x.into(),
                                            bounds.origin.y.into(),
                                            bounds.size.width.into(),
                                            bounds.size.height.into(),
                                            workout,
                                            query.as_ptr(),
                                        );
                                    },
                                )
                                .size_full(),
                            ),
                    )
                })
                .when(!matches!(self.page, Page::Search | Page::Queue), |d| {
                    d.child(self.phone_search(cx))
                }),
        );
        if self.page == Page::Search && self.rows.is_empty() {
            return content.child(div().px(px(14.)).text_color(color(DIM)).child(
                if self.query.trim().is_empty() {
                    "Search your library by song, artist or album."
                } else {
                    "No matching tracks"
                },
            ));
        }
        if !self.choices.is_empty() {
            return content.child(
                uniform_list(
                    "phone-matches",
                    self.choices.len(),
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                div()
                                    .id(("match", i))
                                    .h(px(60.))
                                    .px(px(14.))
                                    .flex()
                                    .items_center()
                                    .child(s.choices[i].0.clone())
                                    .on_click(cx.listener(move |s, _, _, cx| s.choose(i, cx)))
                            })
                            .collect()
                    }),
                )
                .flex_1(),
            );
        }
        if !self.rows.is_empty() && !matches!(self.page, Page::Hidden | Page::Search | Page::Queue)
        {
            content = content.child(div().px(px(12.)).pb(px(8.)).flex().child(self.phone_action(
                "mix-tracks",
                "Shuffle + loop",
                Action::Shuffle,
                false,
                cx,
            )));
        }
        let list = uniform_list(
            "phone-tracks",
            self.rows.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|r| {
                        let index = s.rows[r];
                        let t = &s.lib.data.tracks[index];
                        let target = s
                            .queue_drag
                            .as_ref()
                            .is_some_and(|d| d.to == r && d.from != r);
                        div()
                            .w_full()
                            .h(px(70.))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(color(EDGE))
                            .when(
                                s.page == Page::Queue && s.lib.queue.position == Some(r),
                                |row| row.border_l_2().border_color(color(ACCENT)),
                            )
                            .when(target, |row| row.border_t_2().border_color(color(ACCENT)))
                            .bg(color(
                                if s.queue_drag.as_ref().is_some_and(|d| d.from == r)
                                    || s.selection.contains(&r)
                                {
                                    SELECTED
                                } else {
                                    GLASS
                                },
                            ))
                            .child(
                                div()
                                    .id(("play-track", r))
                                    .role(Role::Button)
                                    .aria_label(format!("Play {} by {}", t.title, t.artist))
                                    .h_full()
                                    .px(px(15.))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .truncate()
                                            .text_color(color(PHOSPHOR))
                                            .child(t.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .truncate()
                                            .text_color(color(DIM))
                                            .child(
                                                [t.artist.as_str(), t.album.as_str()]
                                                    .into_iter()
                                                    .filter(|s| !s.is_empty())
                                                    .collect::<Vec<_>>()
                                                    .join(" · "),
                                            ),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.select(r, false, false);
                                        s.menu = false;
                                        if s.page != Page::Hidden {
                                            s.play_row(r);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .when(s.page == Page::Search, |mut row| {
                                for (id, title, next) in [
                                    ("search-next", "Next", true),
                                    ("search-append", "+ Queue", false),
                                ] {
                                    row = row.child(
                                        div()
                                            .id((id, r))
                                            .role(Role::Button)
                                            .aria_label(format!(
                                                "{} {}",
                                                if next { "Play next" } else { "Add to queue" },
                                                t.title
                                            ))
                                            .px(px(8.))
                                            .min_w(px(44.))
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(14.))
                                            .text_color(color(ACCENT))
                                            .child(title)
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                s.add(vec![index], next);
                                                cx.notify();
                                            })),
                                    );
                                }
                                row
                            })
                            .when(s.page != Page::Search, |row| {
                                row.child(
                                    div()
                                        .id(("options", r))
                                        .role(Role::Button)
                                        .aria_label(format!("Options for {}", t.title))
                                        .w(px(58.))
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(22.))
                                        .child("···")
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            let close = s.menu && s.selection.contains(&r);
                                            s.select(r, false, false);
                                            s.menu = !close;
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(s.page == Page::Queue, |row| {
                                row.child(
                                    div()
                                        .id(("queue-drag-handle", r))
                                        .role(Role::Button)
                                        .aria_label(format!("Reorder {}", t.title))
                                        .aria_description(
                                            "Drag up or down. Activate for move controls.",
                                        )
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            s.select(r, false, false);
                                            s.menu = true;
                                            cx.notify()
                                        }))
                                        .w(px(52.))
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(24.))
                                        .text_color(color(DIM))
                                        .child("≡"),
                                )
                            })
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        content = content.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(list)
                .when(self.page == Page::Queue, |d| {
                    d.child(self.queue_drag_surface(cx))
                }),
        );
        if self.menu {
            let mut actions = div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .p(px(8.))
                .bg(color(PANEL));
            if self.page == Page::Hidden {
                actions =
                    actions.child(self.button("restore", "Restore", Action::Restore, true, cx));
            } else {
                for (id, title, action) in [
                    ("next", "Play next", Action::Enqueue(true)),
                    ("append", "Queue last", Action::Enqueue(false)),
                    ("keep", "Keep", Action::Keep),
                    ("exclude", "Exclude", Action::Exclude),
                    ("hide", "Hide", Action::Hide),
                ] {
                    actions = actions.child(self.button(id, title, action, false, cx));
                }
                if self.page == Page::Queue {
                    if let Some(&from) = self.selection.first() {
                        for (label, to) in [
                            ("Move up", from.checked_sub(1)),
                            ("Move down", from.checked_add(1)),
                        ] {
                            if let Some(to) = to.filter(|n| *n < self.rows.len()) {
                                let id = self.lib.queue.ids[from].clone();
                                let count = self.rows.len();
                                actions = actions.child(touch_key(label, label, false).on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        s.move_queue_entry(from, to, &id, count, cx);
                                    }),
                                ));
                            }
                        }
                    }
                    actions =
                        actions.child(self.button("remove", "Remove", Action::Remove, false, cx));
                }
                if matches!(self.page, Page::Playlist(_)) {
                    actions =
                        actions.child(self.button("pin", "Pin / unpin", Action::Pin, false, cx));
                }
            }
            content = content.child(actions);
        }
        content
    }
    fn queue_drag_surface(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let drag_y = self.queue_drag.as_ref().map(|d| d.y);
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if let Some(y) = drag_y {
                    let top = bounds.origin.y;
                    let bottom = top + bounds.size.height;
                    let edge = px(40.);
                    let speed = if y < top + edge {
                        ((top + edge - y) * 0.22).min(px(12.))
                    } else if y > bottom - edge {
                        -((y + edge - bottom) * 0.22).min(px(12.))
                    } else {
                        px(0.)
                    };
                    if speed != px(0.) {
                        let owner = owner.clone();
                        window.on_next_frame(move |_, cx| {
                            let _ = owner.update(cx, |s, cx| {
                                if s.queue_drag.is_none() {
                                    return;
                                }
                                let scroll = s.scroll.0.borrow().base_handle.clone();
                                let offset = scroll.offset();
                                let next = (offset.y + speed).clamp(-scroll.max_offset().y, px(0.));
                                if next != offset.y {
                                    scroll.set_offset(point(offset.x, next));
                                    if let Some(d) = s.queue_drag.as_mut() {
                                        d.to = queue_row_at(y, bounds, next, d.count);
                                    }
                                    cx.notify();
                                }
                            });
                        });
                    }
                }
                window.on_mouse_event(move |event: &TouchDragEvent, phase, w, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = owner.update(cx, |s, cx| {
                        let y = event.position.y;
                        let offset = s.scroll.0.borrow().base_handle.offset().y;
                        match event.phase {
                            TouchPhase::Started => {
                                if !bounds.contains(&event.start_position)
                                    || event.start_position.x < bounds.right() - px(52.)
                                    || s.rows.is_empty()
                                    || s.pending.is_some()
                                {
                                    return;
                                }
                                let r = queue_row_at(y, bounds, offset, s.rows.len());
                                if y >= bounds.origin.y + offset + px(70. * s.rows.len() as f32) {
                                    return;
                                }
                                s.queue_drag = Some(crate::workspace::PhoneQueueDrag {
                                    from: r,
                                    to: r,
                                    id: s.lib.queue.ids[r].clone(),
                                    count: s.rows.len(),
                                    y,
                                });
                                w.prevent_default();
                            }
                            TouchPhase::Moved => {
                                let Some(d) = s.queue_drag.as_mut() else {
                                    return;
                                };
                                d.y = y;
                                d.to = queue_row_at(y, bounds, offset, d.count);
                            }
                            TouchPhase::Ended => {
                                let Some(d) = s.queue_drag.take() else { return };
                                s.move_queue_entry(
                                    d.from,
                                    queue_row_at(y, bounds, offset, d.count),
                                    &d.id,
                                    d.count,
                                    cx,
                                );
                            }
                            TouchPhase::Cancelled => {
                                s.queue_drag = None;
                            }
                        }
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }
    fn rating_controls(&self, track: &crate::library::Track, cx: &mut Context<Self>) -> Div {
        let current = self.ratings.get(&track.id).copied().unwrap_or(0);
        let mut label = div()
            .min_h(px(44.))
            .flex()
            .items_center()
            .justify_between()
            .child(caption("YOUR RATING"));
        let mut keys = div().flex().gap(px(6.));
        for value in 1_u8..=5 {
            let request = serde_json::json!({"id":track.id,"title":track.title,"artist":track.artist,"album":track.album,"value":value});
            keys = keys.child(
                touch_key(
                    ("track-rating", value as usize),
                    value.to_string(),
                    current == value,
                )
                .on_click(
                    cx.listener(move |_, _, _, _| crate::audio::send("rateTrack", request.clone())),
                ),
            );
        }
        if current > 0 {
            let clear = serde_json::json!({"id":track.id,"title":track.title,"artist":track.artist,"album":track.album,"value":0});
            label = label.child(
                div()
                    .id("clear-rating")
                    .px(px(10.))
                    .min_h(px(44.))
                    .flex()
                    .items_center()
                    .child(caption("Clear"))
                    .on_click(cx.listener(move |_, _, _, _| {
                        crate::audio::send("rateTrack", clear.clone())
                    })),
            );
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(label)
            .child(keys)
    }

    fn phone_player(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let t = self.display_track();
        if t.is_none() {
            return div()
                .flex_1()
                .p(px(18.))
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(14.))
                .child(heading("Nothing queued"))
                .child(self.destination(
                    "browse-empty",
                    "Browse music".into(),
                    String::new(),
                    Page::Work,
                    cx,
                ));
        }
        let art = t.map(|t| {
            self.lib
                .cover_id(&t.album_artist, &t.album)
                .unwrap_or(&t.id)
        });
        let size = (width - 44.)
            .min((height - 495.).max(125.) * 0.71)
            .clamp(120., 480.);
        let status = if self.pending.is_some() {
            "LOADING"
        } else if self.playing {
            "PLAYING"
        } else if self.ended {
            "FINISHED"
        } else if t.is_some() {
            "PAUSED"
        } else {
            "STANDBY"
        };
        let mut stack = pane("phone-deck")
            .child(
                div()
                    .flex_none()
                    .py(px(10.))
                    .flex()
                    .justify_center()
                    .bg(finish(STATUS, GLASS))
                    .child(self.sleeve(art, size)),
            )
            .child(
                div()
                    .px(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(caption(status))
                    .child(
                        div()
                            .text_size(px(27.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(color(PHOSPHOR))
                            .child(
                                t.map_or_else(|| "Choose a recording".into(), |t| t.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(17.))
                            .child(t.map_or_else(String::new, |t| t.artist.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .text_color(color(DIM))
                            .child(t.map_or_else(String::new, |t| t.album.clone())),
                    ),
            );
        if let Some(track) = t {
            stack = stack.child(self.rating_controls(track, cx));
        }
        if self.show_eq {
            stack = pane("phone-equalizer")
                .child(heading("Equalizer"))
                .child(self.eq_panel(cx));
        }
        if self.inspector {
            stack = pane("phone-signal").child(heading("Signal path"));
            for (label, value) in [
                ("SOURCE", &self.source),
                ("ACTIVE STREAM", &self.active),
                ("OUTPUT", &self.output),
                ("EQ", &self.eq_route),
            ] {
                if !value.is_empty() {
                    stack = stack.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(caption(label))
                            .child(value.clone()),
                    );
                }
            }
            if self.can_match || self.matching {
                stack = stack.child(
                    self.phone_action(
                        "match-rate",
                        if self.matching {
                            "Rate matching on"
                        } else {
                            "Match output rate"
                        },
                        Action::Match,
                        self.matching,
                        cx,
                    )
                    .flex_none(),
                );
            }
        }
        let mode = match self.lib.queue.mode.as_str() {
            "One song" => "Loop one",
            "All" => "Loop all",
            _ => "Loop off",
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(stack)
            .child(
                div()
                    .px(px(18.))
                    .pt(px(6.))
                    .bg(color(GLASS))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(rack::counter(self.elapsed()))
                            .child(clock(self.track_duration())),
                    )
                    .child(self.timeline(cx)),
            )
            .child(
                div()
                    .flex_none()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .bg(metal())
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(self.phone_action("prev", "◀◀", Action::Previous, false, cx))
                            .child(
                                self.phone_action(
                                    "play",
                                    if self.playing { "Pause" } else { "Play" },
                                    Action::Toggle,
                                    true,
                                    cx,
                                )
                                .flex_grow(1.6)
                                .min_w(px(112.)),
                            )
                            .child(self.phone_action("next-track", "▶▶", Action::Next, false, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(self.phone_action(
                                "loop",
                                mode,
                                Action::Repeat,
                                mode != "Loop off",
                                cx,
                            ))
                            .child(self.phone_action(
                                "eq",
                                "EQ",
                                Action::Equalizer,
                                self.show_eq,
                                cx,
                            ))
                            .child(self.phone_action(
                                "signal",
                                "Signal",
                                Action::Inspect,
                                self.inspector,
                                cx,
                            )),
                    ),
            )
    }
    pub(super) fn phone(&self, width: f32, w: &Window, cx: &mut Context<Self>) -> Div {
        if self.page != Page::Search || self.now_view {
            unsafe {
                pw_library_search_field(0., 0., 0., 0., false, std::ptr::null());
            }
        }
        let safe = w.insets().effective();
        let mut shell = div()
            .size_full()
            .flex()
            .flex_col()
            .pt(safe.top)
            .pb(safe.bottom)
            .pl(safe.left)
            .pr(safe.right)
            .bg(color(BG))
            .text_color(color(TEXT))
            .font_family(MONO)
            .text_size(px(16.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.mode_switch(cx))
            .on_back_gesture(cx.listener(|s, event: &BackGestureEvent, _, cx| {
                if !s.now_view && s.back.is_empty() {
                    return;
                }
                if event.phase == BackGesturePhase::Committed {
                    if s.now_view {
                        s.now_view = false;
                        cx.notify()
                    } else {
                        s.action(Action::Back, cx)
                    }
                }
                cx.stop_propagation();
            }));
        shell = if self.now_view {
            shell.child(self.phone_player(width, f32::from(w.viewport_size().height), cx))
        } else if self.page == Page::Work {
            shell.child(self.phone_home(cx))
        } else {
            shell.child(self.phone_tracks(cx))
        };
        if !self.message.is_empty() {
            shell = shell.child(
                div()
                    .px(px(12.))
                    .py(px(5.))
                    .text_color(color(ACCENT))
                    .child(self.message.clone()),
            );
        }
        let mut dock = div()
            .flex()
            .flex_none()
            .p(px(5.))
            .gap(px(5.))
            .bg(color(SIDE));
        for (i, (name, page)) in [
            ("Library", Some(Page::Work)),
            ("Search", Some(Page::Search)),
            ("Queue", Some(Page::Queue)),
            ("Player", None),
        ]
        .into_iter()
        .enumerate()
        {
            let active = page
                .as_ref()
                .map_or(self.now_view, |p| !self.now_view && p == &self.page);
            dock = dock.child(
                touch_key(("phone-tab", i), name, active).on_click(cx.listener(
                    move |s, _, w, cx| {
                        if let Some(p) = &page {
                            s.go(p.clone(), cx);
                        } else {
                            s.now_view = true;
                            s.request_covers();
                        }
                        crate::input::focus(w, &s.focus, cx);
                        cx.notify();
                    },
                )),
            );
        }
        shell.child(dock)
    }
}

fn queue_row_at(y: Pixels, bounds: Bounds<Pixels>, offset: Pixels, count: usize) -> usize {
    ((f32::from(y - bounds.origin.y - offset) / 70.)
        .floor()
        .max(0.) as usize)
        .min(count.saturating_sub(1))
}
