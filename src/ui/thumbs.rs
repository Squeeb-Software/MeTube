//! Loads thumbnails on worker threads (newest request first) and hands the pixels to the UI.

use crate::library::Video;
use crate::Core;
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};

pub enum Src {
    Video(Arc<Video>),
    Url(String),
}

impl Src {
    fn key(&self, w: i32, h: i32) -> String {
        match self {
            Src::Video(v) => format!("v:{}:{w}x{h}", v.id),
            Src::Url(u) => format!("u:{u}:{w}x{h}"),
        }
    }
}

struct Job {
    req: u64,
    src: Src,
    w: i32,
    h: i32,
}

struct Pixels {
    bytes: glib::Bytes,
    alpha: bool,
    w: i32,
    h: i32,
    stride: i32,
}

struct Done {
    req: u64,
    px: Option<Pixels>,
}

pub struct ThumbLoader {
    queue: Arc<(Mutex<Vec<Job>>, Condvar)>,
    rx: mpsc::Receiver<Done>,
    waiting: RefCell<HashMap<u64, (glib::WeakRef<gtk::Image>, String)>>,
    cache: RefCell<HashMap<String, Option<Pixbuf>>>,
    next: Cell<u64>,
}

impl ThumbLoader {
    pub fn new(core: Arc<Core>) -> Rc<ThumbLoader> {
        let queue: Arc<(Mutex<Vec<Job>>, Condvar)> = Arc::new((Mutex::new(vec![]), Condvar::new()));
        let (tx, rx) = mpsc::channel::<Done>();
        for _ in 0..4 {
            let q = queue.clone();
            let tx = tx.clone();
            let core = core.clone();
            std::thread::spawn(move || loop {
                let job = {
                    let mut g = q.0.lock().unwrap();
                    loop {
                        if let Some(j) = g.pop() {
                            break j;
                        }
                        g = q.1.wait(g).unwrap();
                    }
                };
                let path = match &job.src {
                    Src::Video(v) => core.lib.thumbnail_path(v),
                    Src::Url(u) => core.feeds.thumb_file(u),
                };
                let px = path.and_then(|p| Pixbuf::from_file_at_scale(&p, job.w, job.h, true).ok()).map(|pb| Pixels {
                    bytes: pb.read_pixel_bytes(),
                    alpha: pb.has_alpha(),
                    w: pb.width(),
                    h: pb.height(),
                    stride: pb.rowstride(),
                });
                if tx.send(Done { req: job.req, px }).is_err() {
                    break;
                }
            });
        }
        let me = Rc::new(ThumbLoader { queue, rx, waiting: RefCell::new(HashMap::new()), cache: RefCell::new(HashMap::new()), next: Cell::new(1) });
        let weak = Rc::downgrade(&me);
        glib::timeout_add_local(std::time::Duration::from_millis(40), move || match weak.upgrade() {
            Some(t) => {
                t.poll();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        me
    }

    pub fn load(&self, img: &gtk::Image, src: Src, w: i32, h: i32) {
        let key = src.key(w, h);
        if let Some(c) = self.cache.borrow().get(&key) {
            if let Some(pb) = c {
                img.set_from_pixbuf(Some(pb));
            }
            return;
        }
        let req = self.next.get();
        self.next.set(req + 1);
        self.waiting.borrow_mut().insert(req, (img.downgrade(), key));
        self.queue.0.lock().unwrap().push(Job { req, src, w, h });
        self.queue.1.notify_one();
    }

    /// Forget queued work for the page we just left.
    pub fn clear_queue(&self) {
        self.queue.0.lock().unwrap().clear();
        self.waiting.borrow_mut().clear();
    }

    /// Drop a cached thumbnail (after a video was re-downloaded etc.).
    pub fn forget_all(&self) {
        self.cache.borrow_mut().clear();
    }

    fn poll(&self) {
        while let Ok(d) = self.rx.try_recv() {
            let Some((weak, key)) = self.waiting.borrow_mut().remove(&d.req) else { continue };
            let pb = d.px.map(|p| Pixbuf::from_bytes(&p.bytes, Colorspace::Rgb, p.alpha, 8, p.w, p.h, p.stride));
            {
                let mut c = self.cache.borrow_mut();
                if c.len() > 1500 {
                    c.clear();
                }
                c.insert(key, pb.clone());
            }
            if let (Some(img), Some(pb)) = (weak.upgrade(), pb) {
                img.set_from_pixbuf(Some(&pb));
            }
        }
    }
}
