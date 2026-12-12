//! Small widget builders and dialogs.

use super::App;
use gtk::prelude::*;
use gtk::{gdk, glib, pango};
use std::rc::Rc;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    for c in classes {
        l.style_context().add_class(c);
    }
    l
}

/// A label that wraps onto at most `lines` lines and ends with "…".
pub fn wrap_label(text: &str, lines: i32, max_chars: i32, classes: &[&str]) -> gtk::Label {
    let l = label(text, classes);
    l.set_line_wrap(true);
    l.set_line_wrap_mode(pango::WrapMode::WordChar);
    l.set_ellipsize(pango::EllipsizeMode::End);
    l.set_lines(lines);
    l.set_max_width_chars(max_chars);
    l.set_yalign(0.0);
    l
}

pub fn para(text: &str, classes: &[&str]) -> gtk::Label {
    let l = label(text, classes);
    l.set_line_wrap(true);
    l.set_line_wrap_mode(pango::WrapMode::WordChar);
    l.set_max_width_chars(110);
    l
}

pub fn button(text: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    if !class.is_empty() {
        b.style_context().add_class(class);
    }
    b.set_valign(gtk::Align::Center);
    b
}

pub fn icon_button(icon: &str, text: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::new();
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bx.pack_start(&gtk::Image::from_icon_name(Some(icon), gtk::IconSize::Button), false, false, 0);
    if !text.is_empty() {
        bx.pack_start(&gtk::Label::new(Some(text)), false, false, 0);
    }
    b.add(&bx);
    if !class.is_empty() {
        b.style_context().add_class(class);
    }
    b.set_valign(gtk::Align::Center);
    b
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn add_class(w: &impl IsA<gtk::Widget>, class: &str) {
    w.style_context().add_class(class);
}

pub fn clear(container: &impl IsA<gtk::Container>) {
    for c in container.children() {
        container.remove(&c);
    }
}

/// Page title row: big title, optional subtitle, and a box on the right for actions.
pub fn page_header(parent: &gtk::Box, title: &str, subtitle: &str) -> gtk::Box {
    let row = hbox(12);
    let text = vbox(2);
    let t = label(title, &["mt-h1"]);
    t.set_selectable(false);
    t.set_line_wrap(true);
    text.pack_start(&t, false, false, 0);
    if !subtitle.is_empty() {
        text.pack_start(&para(subtitle, &["mt-dim"]), false, false, 0);
    }
    row.pack_start(&text, true, true, 0);
    let actions = hbox(8);
    actions.set_valign(gtk::Align::Center);
    row.pack_end(&actions, false, false, 0);
    parent.pack_start(&row, false, false, 0);
    actions
}

pub fn section(parent: &gtk::Box, title: &str) -> gtk::Box {
    let row = hbox(10);
    row.pack_start(&label(title, &["mt-h2"]), false, false, 0);
    let actions = hbox(8);
    row.pack_end(&actions, false, false, 0);
    parent.pack_start(&row, false, false, 0);
    actions
}

/// A red-tinted box with a title, an explanation and room for buttons.
pub fn error_box(title: &str, hint: &str) -> (gtk::Box, gtk::Box) {
    let b = vbox(6);
    add_class(&b, "mt-error");
    let t = para(title, &["mt-title"]);
    b.pack_start(&t, false, false, 0);
    if !hint.is_empty() {
        b.pack_start(&para(hint, &[]), false, false, 0);
    }
    let actions = hbox(8);
    b.pack_start(&actions, false, false, 0);
    (b, actions)
}

pub fn empty_state(parent: &gtk::Box, title: &str, body: &str) -> gtk::Box {
    let b = vbox(10);
    add_class(&b, "mt-panel");
    b.set_margin_top(20);
    b.pack_start(&label(title, &["mt-h2"]), false, false, 0);
    if !body.is_empty() {
        b.pack_start(&para(body, &["mt-dim"]), false, false, 0);
    }
    let actions = hbox(8);
    b.pack_start(&actions, false, false, 0);
    parent.pack_start(&b, false, false, 0);
    actions
}

/// Make a widget clickable (hand cursor, hover state). Left click -> on_click, right click -> on_menu.
pub fn clickable(child: &impl IsA<gtk::Widget>, on_click: impl Fn() + 'static, on_menu: Option<Box<dyn Fn(&gtk::EventBox)>>) -> gtk::EventBox {
    let eb = gtk::EventBox::new();
    eb.add(child);
    eb.add_events(gdk::EventMask::ENTER_NOTIFY_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK | gdk::EventMask::BUTTON_PRESS_MASK);
    eb.connect_realize(|w| {
        if let Some(win) = w.window() {
            win.set_cursor(gdk::Cursor::from_name(&w.display(), "pointer").as_ref());
        }
    });
    eb.connect_button_press_event(move |w, ev| {
        if ev.event_type() == gdk::EventType::ButtonPress {
            match ev.button() {
                1 => on_click(),
                3 => {
                    if let Some(m) = &on_menu {
                        m(w);
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
        }
        glib::Propagation::Stop
    });
    eb
}

pub fn menu_item(menu: &gtk::Menu, text: &str, f: impl Fn() + 'static) -> gtk::MenuItem {
    let it = gtk::MenuItem::with_label(text);
    it.connect_activate(move |_| f());
    menu.append(&it);
    it
}

pub fn popup(menu: &gtk::Menu, attach: &impl IsA<gtk::Widget>) {
    menu.set_attach_widget(Some(attach));
    menu.show_all();
    menu.popup_at_pointer(None);
}

// ---- dialogs ------------------------------------------------------------------------------------

fn dialog(app: &App, title: &str, ok: &str) -> gtk::Dialog {
    let d = gtk::Dialog::with_buttons(
        Some(title),
        Some(&app.window),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("_Cancel", gtk::ResponseType::Cancel), (ok, gtk::ResponseType::Ok)],
    );
    d.set_default_response(gtk::ResponseType::Ok);
    d.set_default_width(460);
    let area = d.content_area();
    area.set_spacing(8);
    area.set_margin_top(12);
    area.set_margin_bottom(12);
    area.set_margin_start(14);
    area.set_margin_end(14);
    d
}

pub fn close(d: &impl IsA<gtk::Widget>) {
    unsafe { d.destroy() };
}

pub fn ask_text(app: &App, title: &str, prompt: &str, initial: &str, ok: &str) -> Option<String> {
    let d = dialog(app, title, ok);
    let area = d.content_area();
    if !prompt.is_empty() {
        area.pack_start(&para(prompt, &[]), false, false, 0);
    }
    let e = gtk::Entry::new();
    e.set_text(initial);
    e.set_activates_default(true);
    area.pack_start(&e, false, false, 0);
    d.show_all();
    let r = d.run();
    let text = e.text().trim().to_string();
    close(&d);
    (r == gtk::ResponseType::Ok && !text.is_empty()).then_some(text)
}

/// A name plus a longer description.
pub fn ask_name_desc(app: &App, title: &str, name_label: &str, name: &str, desc: &str, ok: &str, hint: &str) -> Option<(String, String)> {
    let d = dialog(app, title, ok);
    let area = d.content_area();
    area.pack_start(&label(name_label, &["mt-dim"]), false, false, 0);
    let e = gtk::Entry::new();
    e.set_text(name);
    e.set_activates_default(true);
    area.pack_start(&e, false, false, 0);
    area.pack_start(&label("Description (optional)", &["mt-dim"]), false, false, 0);
    let tv = gtk::TextView::new();
    tv.set_wrap_mode(gtk::WrapMode::WordChar);
    tv.buffer().unwrap().set_text(desc);
    let sw = gtk::ScrolledWindow::builder().min_content_height(90).build();
    sw.add(&tv);
    sw.set_shadow_type(gtk::ShadowType::In);
    area.pack_start(&sw, true, true, 0);
    if !hint.is_empty() {
        area.pack_start(&para(hint, &["mt-dim"]), false, false, 0);
    }
    d.show_all();
    let r = d.run();
    let b = tv.buffer().unwrap();
    let desc = b.text(&b.start_iter(), &b.end_iter(), false).map(|s| s.trim().to_string()).unwrap_or_default();
    let name = e.text().trim().to_string();
    close(&d);
    (r == gtk::ResponseType::Ok).then_some((name, desc))
}

pub fn confirm(app: &App, title: &str, body: &str, ok: &str) -> bool {
    let d = gtk::MessageDialog::new(Some(&app.window), gtk::DialogFlags::MODAL, gtk::MessageType::Question, gtk::ButtonsType::None, title);
    d.set_secondary_text(Some(body));
    d.add_button("_Cancel", gtk::ResponseType::Cancel);
    d.add_button(ok, gtk::ResponseType::Ok);
    d.set_default_response(gtk::ResponseType::Ok);
    let r = d.run();
    close(&d);
    r == gtk::ResponseType::Ok
}

pub fn message(app: &App, title: &str, body: &str, error: bool) {
    let d = gtk::MessageDialog::new(
        Some(&app.window),
        gtk::DialogFlags::MODAL,
        if error { gtk::MessageType::Error } else { gtk::MessageType::Info },
        gtk::ButtonsType::Close,
        title,
    );
    if !body.is_empty() {
        d.set_secondary_text(Some(body));
    }
    d.run();
    close(&d);
}

/// Show long text (logs, command output) in a scrollable monospace box.
pub fn show_text(app: &App, title: &str, text: &str) {
    let d = gtk::Dialog::with_buttons(Some(title), Some(&app.window), gtk::DialogFlags::MODAL, &[("_Close", gtk::ResponseType::Close)]);
    d.set_default_size(820, 520);
    let tv = gtk::TextView::new();
    tv.set_monospace(true);
    tv.set_editable(false);
    tv.set_wrap_mode(gtk::WrapMode::WordChar);
    tv.buffer().unwrap().set_text(text);
    let sw = gtk::ScrolledWindow::builder().build();
    sw.add(&tv);
    d.content_area().pack_start(&sw, true, true, 0);
    d.show_all();
    // scroll to the end, where the interesting part of a log is
    let b = tv.buffer().unwrap();
    let mut end = b.end_iter();
    tv.scroll_to_iter(&mut end, 0.0, false, 0.0, 1.0);
    d.run();
    close(&d);
}

pub fn choose_dir(app: &App, title: &str) -> Option<std::path::PathBuf> {
    let d = gtk::FileChooserDialog::with_buttons(
        Some(title),
        Some(&app.window),
        gtk::FileChooserAction::SelectFolder,
        &[("_Cancel", gtk::ResponseType::Cancel), ("_Select", gtk::ResponseType::Accept)],
    );
    for p in ["/media", "/mnt"] {
        let _ = d.add_shortcut_folder(p);
    }
    let r = d.run();
    let f = d.filename();
    close(&d);
    if r == gtk::ResponseType::Accept { f } else { None }
}

/// A searchable list of every folder in every library. Returns the chosen folder key.
pub fn folder_list(app: &Rc<App>, selected: Option<&str>) -> (gtk::Box, Rc<std::cell::RefCell<Option<String>>>, gtk::ListBox) {
    let core = &app.core;
    let outer = vbox(6);
    let filter = gtk::SearchEntry::new();
    filter.set_placeholder_text(Some("Filter folders…"));
    outer.pack_start(&filter, false, false, 0);
    let lb = gtk::ListBox::new();
    lb.set_selection_mode(gtk::SelectionMode::Single);
    let chosen = Rc::new(std::cell::RefCell::new(selected.map(String::from)));
    let keys: Vec<(String, usize)> = {
        let d = core.lib.read();
        let mut out = vec![];
        fn walk(d: &crate::library::LibData, key: &str, depth: usize, out: &mut Vec<(String, usize)>) {
            out.push((key.to_string(), depth));
            for c in d.children(key) {
                if c.name.to_lowercase() != crate::library::ARCHIVE_DIR {
                    walk(d, &c.key, depth + 1, out);
                }
            }
        }
        for l in &d.libs {
            if d.folders.contains_key(&l.id) {
                walk(&d, &l.id, 0, &mut out);
            }
        }
        out
    };
    let labels: Rc<Vec<(String, String)>> = Rc::new(keys.iter().map(|(k, _)| (k.clone(), core.path_label(k).to_lowercase())).collect());
    let mut select_row = None;
    for (k, depth) in &keys {
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(k);
        let b = hbox(6);
        b.set_margin_start(6 + 18 * *depth as i32);
        b.set_margin_top(3);
        b.set_margin_bottom(3);
        b.pack_start(&gtk::Image::from_icon_name(Some(if *depth == 0 { "drive-harddisk-symbolic" } else { "folder" }), gtk::IconSize::Menu), false, false, 0);
        b.pack_start(&label(&core.folder_label(k), &[]), false, false, 0);
        row.add(&b);
        lb.add(&row);
        if Some(k.as_str()) == selected {
            select_row = Some(row);
        }
    }
    {
        let labels = labels.clone();
        let filter = filter.clone();
        lb.set_filter_func(Some(Box::new(move |row| {
            let q = filter.text().to_lowercase();
            q.is_empty() || labels.get(row.index() as usize).map(|(_, l)| l.contains(q.trim())).unwrap_or(true)
        })));
    }
    {
        let lb2 = lb.clone();
        filter.connect_search_changed(move |_| lb2.invalidate_filter());
    }
    {
        let chosen = chosen.clone();
        let labels = labels.clone();
        lb.connect_row_selected(move |_, row| {
            if let Some(r) = row {
                *chosen.borrow_mut() = labels.get(r.index() as usize).map(|(k, _)| k.clone());
            }
        });
    }
    let sw = gtk::ScrolledWindow::builder().min_content_height(260).hscrollbar_policy(gtk::PolicyType::Never).build();
    sw.set_shadow_type(gtk::ShadowType::In);
    sw.add(&lb);
    outer.pack_start(&sw, true, true, 0);
    if let Some(r) = select_row {
        lb.select_row(Some(&r));
        let r2 = r.clone();
        glib::idle_add_local_once(move || r2.grab_focus());
    }
    (outer, chosen, lb)
}

/// Dialog: pick a folder (with a "New folder" button). Returns the folder key.
pub fn pick_folder(app: &Rc<App>, title: &str, ok: &str, selected: Option<&str>) -> Option<String> {
    let d = dialog(app, title, ok);
    d.set_default_size(520, 560);
    let (list, chosen, _) = folder_list(app, selected);
    let area = d.content_area();
    area.pack_start(&list, true, true, 0);
    let newb = icon_button("folder-new-symbolic", "New folder inside the selected one…", "");
    newb.set_halign(gtk::Align::Start);
    area.pack_start(&newb, false, false, 0);
    {
        let app = app.clone();
        let chosen = chosen.clone();
        let d2 = d.clone();
        newb.connect_clicked(move |_| {
            let Some(parent) = chosen.borrow().clone() else {
                message(&app, "Select a folder first", "The new folder is created inside the selected one.", false);
                return;
            };
            if let Some(name) = ask_text(&app, "New folder", &format!("Create a folder inside “{}”:", app.core.folder_label(&parent)), "", "Create") {
                match app.core.lib.make_folder(&parent, &name) {
                    Ok(k) => {
                        *chosen.borrow_mut() = Some(k);
                        d2.response(gtk::ResponseType::Ok);
                    }
                    Err(e) => message(&app, "Couldn't create the folder", &e, true),
                }
            }
        });
    }
    d.show_all();
    let r = d.run();
    close(&d);
    if r == gtk::ResponseType::Ok { chosen.borrow().clone() } else { None }
}

/// Dialog: add videos to one of your playlists (or a new one).
pub fn pick_playlist(app: &Rc<App>, ids: &[String]) {
    let core = &app.core;
    let pls = core.playlists.read(|p| p.playlists.clone());
    let d = dialog(app, "Save to playlist", "_Save");
    let area = d.content_area();
    area.pack_start(&para(&format!("Add {} to a playlist. The files stay where they are.", if ids.len() == 1 { "this video".to_string() } else { format!("{} videos", ids.len()) }), &["mt-dim"]), false, false, 0);
    let lb = gtk::ListBox::new();
    for p in &pls {
        let row = gtk::ListBoxRow::new();
        let b = hbox(8);
        b.set_margin_top(6);
        b.set_margin_bottom(6);
        b.set_margin_start(6);
        b.pack_start(&gtk::Image::from_icon_name(Some("view-list-symbolic"), gtk::IconSize::Menu), false, false, 0);
        b.pack_start(&label(&p.name, &[]), false, false, 0);
        let have = ids.iter().filter(|i| p.items.contains(i)).count();
        let note = if have == ids.len() { "already in it".to_string() } else { format!("{} videos", p.items.len()) };
        b.pack_end(&label(&note, &["mt-dim"]), false, false, 6);
        row.add(&b);
        lb.add(&row);
    }
    let new_row = gtk::ListBoxRow::new();
    let nb = hbox(8);
    nb.set_margin_top(6);
    nb.set_margin_bottom(6);
    nb.set_margin_start(6);
    nb.pack_start(&gtk::Image::from_icon_name(Some("list-add-symbolic"), gtk::IconSize::Menu), false, false, 0);
    nb.pack_start(&label("New playlist…", &["mt-title"]), false, false, 0);
    new_row.add(&nb);
    lb.add(&new_row);
    if let Some(r) = lb.row_at_index(0) {
        lb.select_row(Some(&r));
    }
    {
        let d2 = d.clone();
        lb.connect_row_activated(move |_, _| d2.response(gtk::ResponseType::Ok));
    }
    let sw = gtk::ScrolledWindow::builder().min_content_height(240).hscrollbar_policy(gtk::PolicyType::Never).build();
    sw.set_shadow_type(gtk::ShadowType::In);
    sw.add(&lb);
    area.pack_start(&sw, true, true, 0);
    d.show_all();
    let r = d.run();
    let idx = lb.selected_row().map(|r| r.index() as usize);
    close(&d);
    if r != gtk::ResponseType::Ok {
        return;
    }
    let Some(idx) = idx else { return };
    if idx >= pls.len() {
        if let Some((name, desc)) = ask_name_desc(app, "New playlist", "Name", "", "", "_Create", "") {
            if name.is_empty() {
                return;
            }
            let id = crate::util::new_id(10);
            let now = crate::util::now();
            core.playlists.update(|p| {
                p.playlists.push(crate::store::Playlist { id: id.clone(), name: name.clone(), description: desc, items: ids.to_vec(), created: now, updated: now })
            });
            app.toast(&format!("Saved to “{name}”"));
        }
    } else {
        let pid = pls[idx].id.clone();
        core.playlists.update(|p| {
            if let Some(pl) = p.playlists.iter_mut().find(|p| p.id == pid) {
                for i in ids {
                    if !pl.items.contains(i) {
                        pl.items.push(i.clone());
                    }
                }
                pl.updated = crate::util::now();
            }
        });
        app.toast(&format!("Saved to “{}”", pls[idx].name));
    }
    app.refresh_sidebar();
}

/// Run `work` on a background thread, then `done` with its result on the UI thread.
pub fn bg<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    glib::MainContext::default().spawn_local(async move {
        if let Ok(r) = gtk::gio::spawn_blocking(work).await {
            done(r);
        }
    });
}
