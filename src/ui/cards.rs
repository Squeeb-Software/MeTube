//! Video cards, paged grids and the right-click menu.

use super::thumbs::Src;
use super::widgets::*;
use super::{App, Queue, Route};
use crate::library::{TidyFile, Video};
use crate::util::*;
use gtk::prelude::*;
use std::rc::Rc;
use std::sync::Arc;

pub const THUMB_W: i32 = 320;
pub const THUMB_H: i32 = 180;
const PAGE: usize = 60;

pub fn flowbox() -> gtk::FlowBox {
    let fb = gtk::FlowBox::new();
    fb.set_selection_mode(gtk::SelectionMode::None);
    fb.set_homogeneous(true);
    fb.set_min_children_per_line(1);
    fb.set_max_children_per_line(12);
    fb.set_column_spacing(8);
    fb.set_row_spacing(14);
    fb.set_valign(gtk::Align::Start);
    fb
}

/// Thumbnail with a black frame; image is letterboxed (portrait videos aren't cropped or stretched).
pub fn thumb_frame(app: &Rc<App>, src: Src, w: i32, h: i32) -> (gtk::Overlay, gtk::Image) {
    let img = gtk::Image::new();
    let frame = gtk::EventBox::new();
    frame.add(&img);
    frame.set_size_request(w, h);
    add_class(&frame, "mt-thumb");
    let ov = gtk::Overlay::new();
    ov.add(&frame);
    app.thumbs.load(&img, src, w, h);
    (ov, img)
}

pub fn video_meta_line(app: &App, v: &Video, show_folder: bool) -> String {
    let mut parts = vec![];
    if let Some(c) = &v.channel {
        parts.push(c.clone());
    }
    if show_folder {
        parts.push(app.core.folder_label(&v.folder));
    }
    parts.join(" · ")
}

pub fn video_sub_line(v: &Video) -> String {
    let mut parts = vec![];
    if let Some(n) = v.view_count {
        parts.push(format!("{} views", fmt_count(n)));
    }
    if let Some(d) = &v.upload_date {
        parts.push(fmt_upload_date(d));
    } else {
        parts.push(format!("added {}", fmt_ago(v.added)));
    }
    if let Some(h) = v.height {
        if h >= 2000 {
            parts.push("4K".into());
        } else if h >= 1000 {
            parts.push("HD".into());
        }
    }
    parts.join(" · ")
}

/// One video card. `queue` is what plays next when you click it.
pub fn video_card(app: &Rc<App>, v: &Arc<Video>, queue: Rc<Queue>, show_folder: bool) -> gtk::Widget {
    let card = vbox(6);
    card.set_size_request(THUMB_W, -1);
    let (ov, _) = thumb_frame(app, Src::Video(v.clone()), THUMB_W, THUMB_H);
    let prog = app.core.progress(&v.id);
    let dur = fmt_duration(v.duration);
    if !dur.is_empty() {
        let b = label(&dur, &["mt-badge"]);
        b.set_halign(gtk::Align::End);
        b.set_valign(gtk::Align::End);
        b.set_margin_bottom(if prog.as_ref().map(|p| p.position > 0.0).unwrap_or(false) { 8 } else { 6 });
        ov.add_overlay(&b);
    }
    if let Some(p) = &prog {
        if p.watched {
            let b = label("WATCHED", &["mt-badge"]);
            b.set_halign(gtk::Align::Start);
            b.set_valign(gtk::Align::End);
            ov.add_overlay(&b);
        } else if p.position > 0.0 {
            let total = v.duration.or(p.duration).unwrap_or(0.0);
            if total > 0.0 {
                let bar = gtk::ProgressBar::new();
                add_class(&bar, "mt-bar");
                bar.set_fraction((p.position / total).clamp(0.02, 1.0));
                bar.set_valign(gtk::Align::End);
                ov.add_overlay(&bar);
            }
        }
    }
    let selecting = app.select_mode.get();
    let is_sel = app.selected.borrow().contains(&v.id);
    if selecting {
        let b = label(if is_sel { "✓ SELECTED" } else { "SELECT" }, &["mt-badge", if is_sel { "mt-badge-blue" } else { "mt-badge" }]);
        b.set_halign(gtk::Align::Start);
        b.set_valign(gtk::Align::Start);
        ov.add_overlay(&b);
    }
    card.pack_start(&ov, false, false, 0);
    let title = wrap_label(&v.title, 2, 34, &["mt-card-title"]);
    title.set_tooltip_text(Some(&v.title));
    card.pack_start(&title, false, false, 0);
    let meta = video_meta_line(app, v, show_folder);
    if !meta.is_empty() {
        let l = label(&meta, &["mt-dim"]);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        l.set_max_width_chars(36);
        card.pack_start(&l, false, false, 0);
    }
    let sub = label(&video_sub_line(v), &["mt-dim"]);
    sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    sub.set_max_width_chars(36);
    card.pack_start(&sub, false, false, 0);

    let click = {
        let app = app.clone();
        let id = v.id.clone();
        move || {
            if app.select_mode.get() {
                let mut s = app.selected.borrow_mut();
                if !s.remove(&id) {
                    s.insert(id.clone());
                }
                drop(s);
                app.rerender_in_place();
            } else {
                app.play(&id, Some((*queue).clone()));
            }
        }
    };
    let menu = {
        let app = app.clone();
        let v = v.clone();
        Box::new(move |w: &gtk::EventBox| video_menu(&app, &v, w)) as Box<dyn Fn(&gtk::EventBox)>
    };
    let eb = clickable(&card, click, Some(menu));
    add_class(&eb, "mt-card");
    if is_sel {
        add_class(&eb, "mt-selected");
    }
    eb.upcast()
}

/// Right-click menu for a video.
pub fn video_menu(app: &Rc<App>, v: &Arc<Video>, attach: &impl IsA<gtk::Widget>) {
    let m = gtk::Menu::new();
    let id = v.id.clone();
    {
        let (app, id) = (app.clone(), id.clone());
        menu_item(&m, "Play", move || app.play(&id, None));
    }
    let watched = app.core.progress(&id).map(|p| p.watched).unwrap_or(false);
    {
        let (app, id) = (app.clone(), id.clone());
        menu_item(&m, if watched { "Mark as unwatched" } else { "Mark as watched" }, move || {
            app.core.set_watched(&[id.clone()], !watched);
            app.rerender_in_place();
        });
    }
    {
        let (app, id) = (app.clone(), id.clone());
        menu_item(&m, "Save to playlist…", move || pick_playlist(&app, &[id.clone()]));
    }
    {
        let (app, id) = (app.clone(), id.clone());
        menu_item(&m, "Move to folder…", move || move_videos_dialog(&app, vec![id.clone()]));
    }
    m.append(&gtk::SeparatorMenuItem::new());
    if let Some(ck) = &v.channel_key {
        let (app, ck) = (app.clone(), ck.clone());
        menu_item(&m, &format!("Go to channel: {}", v.channel.clone().unwrap_or_default()), move || app.go(Route::Channel(ck.clone())));
    }
    {
        let (app, f) = (app.clone(), v.folder.clone());
        menu_item(&m, &format!("Go to folder: {}", app.core.folder_label(&v.folder)), move || app.go(Route::Folder(f.clone())));
    }
    {
        let dir = v.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        menu_item(&m, "Open containing folder", move || open_external(&dir));
    }
    if let Some(u) = &v.webpage_url {
        let u2 = u.clone();
        menu_item(&m, "Open on YouTube", move || open_external(&u2));
        let u3 = u.clone();
        menu_item(&m, "Copy link", move || gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(&u3));
    }
    m.append(&gtk::SeparatorMenuItem::new());
    {
        let (app, id) = (app.clone(), id.clone());
        menu_item(&m, "Select…", move || {
            app.selected.borrow_mut().insert(id.clone());
            app.set_select_mode(true);
        });
    }
    if !v.archived {
        let (app, v) = (app.clone(), v.clone());
        menu_item(&m, "Archive (move to archived/)", move || {
            if confirm(&app, "Archive this video?", &format!("“{}” and its sidecar files move to the archived folder of its library. Nothing is deleted — you can move it back any time.", v.title), "_Archive") {
                let f = TidyFile {
                    path: v.path.clone(),
                    root: v.root,
                    is_video: true,
                    name: v.filename.clone(),
                    folder: v.folder.clone(),
                    size: v.size,
                    video_id: Some(v.id.clone()),
                    duration: v.duration,
                    height: v.height,
                    has_id: v.yt_id.is_some(),
                    keep: false,
                };
                let core = app.core.clone();
                let app2 = app.clone();
                bg(move || core.lib.archive(&[f]), move |(n, errs)| {
                    if !errs.is_empty() {
                        message(&app2, "Couldn't archive it", &errs.join("\n"), true);
                    } else if n > 0 {
                        app2.toast("Moved to archived/");
                    }
                    app2.core.lib.scan_in_background();
                });
            }
        });
    }
    popup(&m, attach);
}

pub fn move_videos_dialog(app: &Rc<App>, ids: Vec<String>) {
    let current = ids.first().and_then(|i| app.core.lib.read().videos.get(i).map(|v| v.folder.clone()));
    let title = if ids.len() == 1 { "Move video to…".to_string() } else { format!("Move {} videos to…", ids.len()) };
    let Some(dest) = pick_folder(app, &title, "_Move here", current.as_deref()) else { return };
    let core = app.core.clone();
    let app2 = app.clone();
    app.toast("Moving…");
    bg(move || core.lib.move_videos(&ids, &dest), move |(n, errs)| {
        if !errs.is_empty() {
            message(&app2, &format!("Moved {n}, but some couldn't be moved"), &errs.join("\n"), true);
        } else {
            app2.toast(&format!("Moved {n} video{}", if n == 1 { "" } else { "s" }));
        }
        app2.select_mode.set(false);
        app2.selected.borrow_mut().clear();
        app2.core.lib.scan_in_background();
    });
}

/// A grid of videos, 60 at a time with a "Show more" button.
pub fn video_grid(app: &Rc<App>, parent: &gtk::Box, videos: Vec<Arc<Video>>, queue_label: &str, show_folder: bool) {
    let ids: Vec<String> = videos.iter().map(|v| v.id.clone()).collect();
    app.page_ids.borrow_mut().extend(ids.iter().cloned());
    let queue = Rc::new(Queue { label: queue_label.to_string(), ids });
    let fb = flowbox();
    parent.pack_start(&fb, false, false, 0);
    let more = button("", "mt-pill");
    more.set_halign(gtk::Align::Center);
    parent.pack_start(&more, false, false, 0);
    let videos = Rc::new(videos);
    let shown = Rc::new(std::cell::Cell::new(0usize));
    // Show enough pages to reach the selection / scroll position after re-renders.
    let add_page = {
        let (app, fb, more, videos, shown, queue) = (app.clone(), fb.clone(), more.clone(), videos.clone(), shown.clone(), queue.clone());
        Rc::new(move || {
            let start = shown.get();
            let end = (start + PAGE).min(videos.len());
            for v in &videos[start..end] {
                let c = video_card(&app, v, queue.clone(), show_folder);
                fb.insert(&c, -1);
            }
            shown.set(end);
            let left = videos.len() - end;
            more.set_label(&format!("Show more ({left} left)"));
            more.set_visible(left > 0);
            more.set_no_show_all(true);
            fb.show_all();
        })
    };
    add_page();
    let pages_needed = app.grid_pages.get();
    for _ in 1..pages_needed {
        if shown.get() < videos.len() {
            add_page();
        }
    }
    {
        let add_page = add_page.clone();
        let app = app.clone();
        more.connect_clicked(move |_| {
            add_page();
            app.grid_pages.set(app.grid_pages.get() + 1);
        });
    }
}

pub fn sort_videos(v: &mut [Arc<Video>], how: &str) {
    match how {
        "oldest" => v.sort_by(|a, b| a.added.total_cmp(&b.added)),
        "title" => v.sort_by_key(|a| a.title.to_lowercase()),
        "longest" => v.sort_by(|a, b| b.duration.unwrap_or(0.0).total_cmp(&a.duration.unwrap_or(0.0))),
        "uploaded" => v.sort_by(|a, b| b.upload_date.cmp(&a.upload_date).then(b.added.total_cmp(&a.added))),
        "playlist" => v.sort_by(|a, b| {
            a.playlist_index.unwrap_or(i64::MAX).cmp(&b.playlist_index.unwrap_or(i64::MAX)).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
        _ => v.sort_by(|a, b| b.added.total_cmp(&a.added)),
    }
}

/// Small horizontal row used in lists (playlist page, up next).
pub fn video_row(app: &Rc<App>, v: &Arc<Video>, w: i32, h: i32) -> gtk::Box {
    let row = hbox(10);
    let (ov, _) = thumb_frame(app, Src::Video(v.clone()), w, h);
    let dur = fmt_duration(v.duration);
    if !dur.is_empty() {
        let b = label(&dur, &["mt-badge", "mt-small"]);
        b.set_halign(gtk::Align::End);
        b.set_valign(gtk::Align::End);
        b.set_margin_end(4);
        b.set_margin_bottom(4);
        ov.add_overlay(&b);
    }
    if app.core.progress(&v.id).map(|p| p.watched).unwrap_or(false) {
        let b = label("WATCHED", &["mt-badge", "mt-small"]);
        b.set_halign(gtk::Align::Start);
        b.set_valign(gtk::Align::End);
        ov.add_overlay(&b);
    }
    row.pack_start(&ov, false, false, 0);
    let text = vbox(3);
    text.pack_start(&wrap_label(&v.title, 2, 40, &["mt-card-title"]), false, false, 0);
    let meta = video_meta_line(app, v, false);
    if !meta.is_empty() {
        let l = label(&meta, &["mt-dim"]);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text.pack_start(&l, false, false, 0);
    }
    row.pack_start(&text, true, true, 0);
    row
}
