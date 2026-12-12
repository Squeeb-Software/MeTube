//! The watch page: mpv embedded on the left, details below, "Up next" on the right.

use super::cards::*;
use super::widgets::*;
use super::{App, Queue, Route};
use crate::library::Video;
use crate::player::{self, Player};
use crate::util::*;
use gtk::prelude::*;
use gtk::{glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

pub struct WatchView {
    pub root: gtk::Paned,
    area: gtk::DrawingArea,
    video_overlay: gtk::Overlay,
    notice: gtk::Label,
    left: gtk::Paned,
    info_scroll: gtk::ScrolledWindow,
    info: gtk::Box,
    side: gtk::Box,
    upnext: gtk::Box,
    upnext_label: gtk::Label,
    autoplay: gtk::CheckButton,
    player: RefCell<Option<Player>>,
    current: RefCell<Option<Arc<Video>>>,
    last_saved: Cell<f64>,
    eof_handled: Cell<bool>,
    fullscreen: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    load_seq: Cell<u64>,
}

impl WatchView {
    pub fn new() -> WatchView {
        let area = gtk::DrawingArea::new();
        area.set_can_focus(true);
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_size_request(480, 270);
        area.connect_draw(|_, cr| {
            cr.set_source_rgb(0.0, 0.0, 0.0);
            let _ = cr.paint();
            glib::Propagation::Stop
        });
        let notice = label("", &["mt-h2"]);
        notice.set_halign(gtk::Align::Center);
        notice.set_valign(gtk::Align::Center);
        notice.set_line_wrap(true);
        notice.set_justify(gtk::Justification::Center);
        notice.set_no_show_all(true);
        let video_overlay = gtk::Overlay::new();
        video_overlay.add(&area);
        video_overlay.add_overlay(&notice);
        add_class(&video_overlay, "mt-video");

        let info = vbox(10);
        info.set_margin_top(14);
        info.set_margin_start(18);
        info.set_margin_end(18);
        info.set_margin_bottom(18);
        let info_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).build();
        info_scroll.add(&info);

        let left = gtk::Paned::new(gtk::Orientation::Vertical);
        left.pack1(&video_overlay, true, false);
        left.pack2(&info_scroll, false, true);

        let side = vbox(8);
        side.set_margin_top(12);
        side.set_margin_start(10);
        side.set_margin_end(10);
        let head = hbox(8);
        let upnext_label = label("Up next", &["mt-h2"]);
        upnext_label.set_ellipsize(pango::EllipsizeMode::End);
        head.pack_start(&upnext_label, true, true, 0);
        let autoplay = gtk::CheckButton::with_label("Autoplay");
        autoplay.set_active(true);
        head.pack_end(&autoplay, false, false, 0);
        side.pack_start(&head, false, false, 0);
        let upnext = vbox(6);
        let up_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).build();
        up_scroll.add(&upnext);
        side.pack_start(&up_scroll, true, true, 0);
        side.set_size_request(400, -1);

        let root = gtk::Paned::new(gtk::Orientation::Horizontal);
        root.pack1(&left, true, false);
        root.pack2(&side, false, true);
        WatchView {
            root,
            area,
            video_overlay,
            notice,
            left,
            info_scroll,
            info,
            side,
            upnext,
            upnext_label,
            autoplay,
            player: RefCell::new(None),
            current: RefCell::new(None),
            last_saved: Cell::new(0.0),
            eof_handled: Cell::new(false),
            fullscreen: Cell::new(false),
            timer: RefCell::new(None),
            load_seq: Cell::new(0),
        }
    }

    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.get()
    }

    /// Stop playback and remember where we were.
    pub fn stop(&self, app: &Rc<App>) {
        if let Some(t) = self.timer.borrow_mut().take() {
            t.remove();
        }
        let p = self.player.borrow_mut().take();
        let cur = self.current.borrow().clone();
        if let (Some(p), Some(v)) = (p, cur) {
            let st = p.stop();
            self.record(app, &v, &st);
        }
        if self.fullscreen.get() {
            self.set_fullscreen(app, false);
        }
    }

    fn record(&self, app: &Rc<App>, v: &Video, st: &player::PlayerState) {
        let dur = st.duration.or(v.duration);
        if st.eof || matches!((st.time_pos, dur), (Some(p), Some(d)) if d > 0.0 && p > d - 15.0 && p / d > 0.9) {
            app.core.set_watched(&[v.id.clone()], true);
            app.core.state.update(|s| {
                if let Some(e) = s.progress.get_mut(&v.id) {
                    e.duration = dur;
                }
            });
        } else if let Some(pos) = st.time_pos {
            if pos > 5.0 {
                app.core.save_position(&v.id, pos, dur);
            }
        }
    }

    pub fn load(&self, app: &Rc<App>, id: &str) {
        self.stop(app);
        let seq = self.load_seq.get() + 1;
        self.load_seq.set(seq);
        let v = app.core.lib.read().videos.get(id).cloned();
        clear(&self.info);
        clear(&self.upnext);
        self.root.show_all();
        let Some(v) = v else {
            self.show_notice("This video isn't in the library any more.\nIt may have been moved or deleted — try Rescan.");
            *self.current.borrow_mut() = None;
            return;
        };
        *self.current.borrow_mut() = Some(v.clone());
        app.window.set_title(&format!("{} — MeTube", v.title));
        self.build_info(app, &v);
        self.build_upnext(app, &v);
        self.info.show_all();
        self.upnext.show_all();
        let total_h = app.window.allocated_height().max(600);
        self.left.set_position((total_h as f64 * 0.66) as i32);
        if !v.path.exists() {
            self.show_notice("The video file is missing.\nIs the drive unplugged?");
            return;
        }
        if !player::mpv_available() {
            self.show_notice("MeTube plays videos with mpv, which isn't installed.\nInstall it with:  sudo apt install mpv");
            return;
        }
        self.notice.hide();
        let prog = app.core.progress(&v.id);
        let start = prog
            .filter(|p| !p.watched && p.position > 5.0)
            .map(|p| p.position)
            .filter(|pos| v.duration.map(|d| *pos < d - 10.0).unwrap_or(true))
            .unwrap_or(0.0);
        // mpv needs our video area to exist on screen first.
        let app2 = app.clone();
        let tries = Rc::new(Cell::new(0));
        glib::timeout_add_local(std::time::Duration::from_millis(30), move || {
            let w = &app2.watch;
            if w.load_seq.get() != seq {
                return glib::ControlFlow::Break;
            }
            tries.set(tries.get() + 1);
            let ready = w.area.is_realized() && w.area.is_mapped() && w.area.allocated_width() > 1;
            if !ready && tries.get() < 60 {
                return glib::ControlFlow::Continue;
            }
            w.start_player(&app2, &v, start);
            glib::ControlFlow::Break
        });
    }

    fn show_notice(&self, text: &str) {
        self.notice.set_text(text);
        self.notice.show();
    }

    fn xid(&self) -> Option<u64> {
        let win = self.area.window()?;
        if !win.ensure_native() {
            return None;
        }
        win.downcast::<gdkx11::X11Window>().ok().map(|w| w.xid() as u64)
    }

    fn start_player(&self, app: &Rc<App>, v: &Arc<Video>, start: f64) {
        let wid = self.xid();
        match Player::start(&v.path, wid, start, &v.title) {
            Ok(p) => {
                *self.player.borrow_mut() = Some(p);
                self.eof_handled.set(false);
                self.last_saved.set(now());
                if wid.is_none() {
                    self.show_notice("Playing in a separate mpv window\n(embedding needs an X11 session).");
                }
                self.area.grab_focus();
                let app2 = app.clone();
                let id = glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
                    app2.watch.poll(&app2);
                    glib::ControlFlow::Continue
                });
                *self.timer.borrow_mut() = Some(id);
            }
            Err(e) => self.show_notice(&e),
        }
    }

    fn poll(&self, app: &Rc<App>) {
        let Some(st) = self.player.borrow().as_ref().map(|p| p.snapshot()) else { return };
        let Some(v) = self.current.borrow().clone() else { return };
        // mpv's own fullscreen (double-click / f in the video) drives MeTube's fullscreen
        if let Some(fs) = st.fullscreen {
            if fs != self.fullscreen.get() {
                self.apply_fullscreen(app, fs);
            }
        }
        if now() - self.last_saved.get() > 5.0 {
            self.last_saved.set(now());
            if !st.eof {
                if let Some(pos) = st.time_pos.filter(|p| *p > 5.0) {
                    app.core.save_position(&v.id, pos, st.duration.or(v.duration));
                }
            }
        }
        if st.eof && !self.eof_handled.get() {
            self.eof_handled.set(true);
            self.record(app, &v, &st);
            if self.autoplay.is_active() {
                if let Some(next) = self.next_id(app, &v.id) {
                    let app2 = app.clone();
                    let cur = v.id.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
                        if *app2.route.borrow() == Route::Watch(cur) {
                            let q = app2.queue.borrow().clone();
                            app2.play(&next, q);
                        }
                    });
                }
            }
        }
        if st.exited {
            // mpv was closed (q key): leave the watch page
            if let Some(t) = self.timer.borrow_mut().take() {
                t.remove();
            }
            if let Some(p) = self.player.borrow_mut().take() {
                let s = p.stop();
                self.record(app, &v, &s);
            }
            if self.fullscreen.get() {
                self.apply_fullscreen(app, false);
            }
            let app2 = app.clone();
            glib::idle_add_local_once(move || app2.back());
        }
    }

    fn queue_ids(&self, app: &Rc<App>, v: &Video) -> (String, Vec<String>) {
        if let Some(q) = app.queue.borrow().as_ref() {
            if q.ids.contains(&v.id) {
                return (q.label.clone(), q.ids.clone());
            }
        }
        // no queue: the rest of the folder
        let mut vids = app.core.lib.read().videos_in(&v.folder, false);
        sort_videos(&mut vids, "playlist");
        if vids.iter().all(|x| x.playlist_index.is_none()) {
            sort_videos(&mut vids, "title");
        }
        (app.core.folder_label(&v.folder), vids.into_iter().map(|x| x.id.clone()).collect())
    }

    fn next_id(&self, app: &Rc<App>, id: &str) -> Option<String> {
        let v = app.core.lib.read().videos.get(id).cloned()?;
        let (_, ids) = self.queue_ids(app, &v);
        let i = ids.iter().position(|x| x == id)?;
        ids.get(i + 1).cloned()
    }

    fn build_upnext(&self, app: &Rc<App>, v: &Arc<Video>) {
        let (label_text, ids) = self.queue_ids(app, v);
        self.upnext_label.set_text(&format!("Up next · {label_text}"));
        self.upnext_label.set_tooltip_text(Some(&label_text));
        let pos = ids.iter().position(|x| *x == v.id).unwrap_or(0);
        let lib = app.core.lib.read();
        // the rest of the queue first, then what came before (so it loops round)
        let order: Vec<&String> = ids[pos + 1..].iter().chain(ids[..pos].iter()).take(40).collect();
        let vids: Vec<Arc<Video>> = order.iter().filter_map(|i| lib.videos.get(*i).cloned()).collect();
        drop(lib);
        let queue = Queue { label: label_text, ids: ids.clone() };
        if vids.is_empty() {
            self.upnext.pack_start(&para("Nothing else in this folder.", &["mt-dim"]), false, false, 0);
        }
        for nv in vids {
            let r = video_row(app, &nv, 168, 94);
            let (app2, id, q) = (app.clone(), nv.id.clone(), queue.clone());
            let menu = {
                let (app, nv) = (app.clone(), nv.clone());
                Box::new(move |w: &gtk::EventBox| video_menu(&app, &nv, w)) as Box<dyn Fn(&gtk::EventBox)>
            };
            let eb = clickable(&r, move || app2.play(&id, Some(q.clone())), Some(menu));
            add_class(&eb, "mt-row");
            self.upnext.pack_start(&eb, false, false, 0);
        }
    }

    fn build_info(&self, app: &Rc<App>, v: &Arc<Video>) {
        let core = &app.core;
        let t = label(&v.title, &["mt-watch-title"]);
        t.set_line_wrap(true);
        t.set_selectable(true);
        self.info.pack_start(&t, false, false, 0);

        let row = hbox(8);
        if let (Some(c), Some(k)) = (&v.channel, &v.channel_key) {
            let b = icon_button("avatar-default-symbolic", c, "mt-pill");
            let (app2, k2) = (app.clone(), k.clone());
            b.connect_clicked(move |_| app2.go(Route::Channel(k2.clone())));
            row.pack_start(&b, false, false, 0);
        }
        let fb = icon_button("folder-symbolic", &core.path_label(&v.folder), "mt-pill");
        {
            let (app2, f) = (app.clone(), v.folder.clone());
            fb.connect_clicked(move |_| app2.go(Route::Folder(f.clone())));
        }
        row.pack_start(&fb, false, false, 0);

        let watched = core.progress(&v.id).map(|p| p.watched).unwrap_or(false);
        let wb = icon_button(if watched { "edit-undo-symbolic" } else { "object-select-symbolic" }, if watched { "Mark unwatched" } else { "Mark watched" }, "mt-pill");
        {
            let (app2, id) = (app.clone(), v.id.clone());
            wb.connect_clicked(move |b| {
                let now_w = app2.core.progress(&id).map(|p| p.watched).unwrap_or(false);
                app2.core.set_watched(&[id.clone()], !now_w);
                b.set_label(if now_w { "Marked unwatched" } else { "Marked watched" });
            });
        }
        let save = icon_button("list-add-symbolic", "Save", "mt-pill");
        {
            let (app2, id) = (app.clone(), v.id.clone());
            save.connect_clicked(move |_| pick_playlist(&app2, &[id.clone()]));
        }
        let mv = icon_button("folder-symbolic", "Move…", "mt-pill");
        {
            let (app2, id) = (app.clone(), v.id.clone());
            mv.connect_clicked(move |_| move_videos_dialog(&app2, vec![id.clone()]));
        }
        let full = icon_button("view-fullscreen-symbolic", "Fullscreen", "mt-pill");
        full.set_tooltip_text(Some("Fullscreen (F or double-click the video; Esc to leave)"));
        {
            let app2 = app.clone();
            full.connect_clicked(move |_| app2.watch.set_fullscreen(&app2, true));
        }
        let actions = hbox(8);
        for b in [&wb, &save, &mv, &full] {
            actions.pack_start(b, false, false, 0);
        }
        if let Some(u) = &v.webpage_url {
            let yb = icon_button("web-browser-symbolic", "YouTube", "mt-pill");
            let u = u.clone();
            yb.connect_clicked(move |_| open_external(&u));
            actions.pack_start(&yb, false, false, 0);
        }
        let more = icon_button("view-more-symbolic", "", "mt-pill");
        {
            let (app2, v2) = (app.clone(), v.clone());
            more.connect_clicked(move |b| video_menu(&app2, &v2, b));
        }
        actions.pack_start(&more, false, false, 0);
        let top = hbox(8);
        top.pack_start(&row, false, false, 0);
        top.pack_end(&actions, false, false, 0);
        self.info.pack_start(&top, false, false, 0);

        // description panel
        let panel = vbox(6);
        add_class(&panel, "mt-panel");
        let mut facts = vec![];
        if let Some(n) = v.view_count {
            facts.push(format!("{} views", fmt_count(n)));
        }
        if let Some(d) = &v.upload_date {
            facts.push(fmt_upload_date(d));
        }
        if let Some(n) = v.like_count {
            facts.push(format!("{} likes", fmt_count(n)));
        }
        if let Some(h) = v.height {
            facts.push(format!("{h}p"));
        }
        let codecs: Vec<String> = [v.vcodec.clone(), v.acodec.clone()].into_iter().flatten().collect();
        if !codecs.is_empty() {
            facts.push(codecs.join("/"));
        }
        facts.push(fmt_size(v.size));
        panel.pack_start(&label(&facts.join(" · "), &["mt-title"]), false, false, 0);
        if !v.description.is_empty() {
            let d = gtk::Label::new(None);
            d.set_markup(&linkify(&v.description));
            d.set_xalign(0.0);
            d.set_line_wrap(true);
            d.set_line_wrap_mode(pango::WrapMode::WordChar);
            d.set_selectable(true);
            d.set_max_width_chars(120);
            panel.pack_start(&d, false, false, 0);
        }
        if !v.tags.is_empty() {
            let tags: Vec<String> = v.tags.iter().take(15).map(|t| format!("#{}", t.replace(' ', ""))).collect();
            panel.pack_start(&para(&tags.join(" "), &["mt-dim"]), false, false, 0);
        }
        let file = label(&v.path.to_string_lossy(), &["mt-dim", "mt-mono"]);
        file.set_selectable(true);
        file.set_line_wrap(true);
        file.set_line_wrap_mode(pango::WrapMode::Char);
        panel.pack_start(&file, false, false, 0);
        self.info.pack_start(&panel, false, false, 0);
        self.info.pack_start(&para("Keys: Space pause · ←/→ seek 5 s · ↑/↓ seek 1 min · 9/0 volume · m mute · f fullscreen · j subtitles · [ ] speed · Esc back", &["mt-dim"]), false, false, 0);
    }

    // ---- fullscreen & keys --------------------------------------------------------------------

    pub fn set_fullscreen(&self, app: &Rc<App>, on: bool) {
        match self.player.borrow().as_ref() {
            Some(p) => p.set_fullscreen(on), // mpv reports back; poll() applies it
            None => self.apply_fullscreen(app, on),
        }
        if self.player.borrow().is_some() {
            self.apply_fullscreen(app, on);
        }
    }

    fn apply_fullscreen(&self, app: &Rc<App>, on: bool) {
        if self.fullscreen.get() == on {
            return;
        }
        self.fullscreen.set(on);
        app.topbar.set_visible(!on);
        app.sidebar_scroll.set_visible(!on);
        self.info_scroll.set_visible(!on);
        self.side.set_visible(!on);
        if on {
            app.window.fullscreen();
        } else {
            app.window.unfullscreen();
            let h = app.window.allocated_height().max(600);
            self.left.set_position((h as f64 * 0.66) as i32);
        }
        self.area.grab_focus();
        let _ = &self.video_overlay;
    }

    pub fn on_key(&self, app: &Rc<App>, name: &str, uni: Option<char>, ctrl: bool) -> glib::Propagation {
        match name {
            "Escape" => {
                if self.fullscreen.get() {
                    self.set_fullscreen(app, false);
                } else {
                    app.back();
                }
                return glib::Propagation::Stop;
            }
            "f" | "F11" if !ctrl => {
                self.set_fullscreen(app, !self.fullscreen.get());
                return glib::Propagation::Stop;
            }
            "BackSpace" => {
                app.back();
                return glib::Propagation::Stop;
            }
            "q" => {
                app.back();
                return glib::Propagation::Stop;
            }
            "N" if !ctrl => {
                let cur = self.current.borrow().as_ref().map(|v| v.id.clone());
                if let Some(next) = cur.and_then(|c| self.next_id(app, &c)) {
                    let q = app.queue.borrow().clone();
                    app.play(&next, q);
                }
                return glib::Propagation::Stop;
            }
            _ => {}
        }
        if ctrl {
            return glib::Propagation::Proceed;
        }
        if let (Some(p), Some(k)) = (self.player.borrow().as_ref(), player::mpv_key(name, uni)) {
            p.keypress(&k);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }
}

/// Escape a description for Pango markup and make its links clickable.
fn linkify(text: &str) -> String {
    use std::sync::LazyLock;
    static URL: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"https?://[^\s<>"]+"#).unwrap());
    let mut out = String::new();
    let mut last = 0;
    for m in URL.find_iter(text) {
        out.push_str(&glib::markup_escape_text(&text[last..m.start()]));
        let u = m.as_str().trim_end_matches(['.', ',', ')', ']']);
        let esc = glib::markup_escape_text(u);
        out.push_str(&format!("<a href=\"{esc}\">{esc}</a>"));
        out.push_str(&glib::markup_escape_text(&m.as_str()[u.len()..]));
        last = m.end();
    }
    out.push_str(&glib::markup_escape_text(&text[last..]));
    out
}
