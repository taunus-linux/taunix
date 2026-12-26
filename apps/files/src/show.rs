//! The picture viewer (over the window) and the music bar (below the list).
use crate::media::{List, Media as Kind};
use crate::{control, picture, text, FilesWindow, Media};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Duration;
use taunus_app::{t, ComponentHandle, Image, Timer, TimerMode};
use taunus_player::{Info, Player};

/// How often the music bar is brought up to date.
const TICK: Duration = Duration::from_millis(300);
/// How often a picture being read is looked for.
const LOOK: Duration = Duration::from_millis(30);

struct Song {
    player: Player,
    info: Info,
    /// keeps the shell from ending the app while it plays
    busy: Option<taunus_core::lifecycle::Busy>,
}

#[derive(Default)]
pub struct Show {
    pictures: List,
    /// waits for the picture being read; asking for another drops the wait for this one
    loading: Timer,
    songs: List,
    song: Option<Song>,
    tick: Timer,
}

pub type Shared = Rc<RefCell<Show>>;

impl Show {
    fn picture(&mut self, ui: &FilesWindow) {
        let m = ui.global::<Media>();
        let Some(path) = self.pictures.current().map(Path::to_path_buf) else { return };
        m.set_picture_open(true);
        m.set_picture_name(path.file_name().unwrap_or_default().to_string_lossy().as_ref().into());
        m.set_picture_count(
            t!("files.picture-of", self.pictures.at + 1, self.pictures.files.len()).into(),
        );
        m.set_picture_first(self.pictures.at == 0);
        m.set_picture_last(self.pictures.at + 1 == self.pictures.files.len());
        m.set_picture_error("".into());
        let (answer, pixels) = channel();
        std::thread::spawn(move || {
            let _ = answer.send(
                picture::load(&path)
                    .map_err(|e| eprintln!("taunus-files: {}: {e}", path.display())),
            );
        });
        let weak = ui.as_weak();
        self.loading.start(TimerMode::Repeated, LOOK, move || {
            let (Ok(pixels), Some(ui)) = (pixels.try_recv(), weak.upgrade()) else { return };
            let m = ui.global::<Media>();
            match pixels {
                Ok(p) => m.set_picture(Image::from_rgba8(p)),
                Err(()) => {
                    m.set_picture(Image::default());
                    m.set_picture_error(t!("files.cant-show").into());
                }
            }
        });
    }

    fn close_picture(&mut self, ui: &FilesWindow) {
        self.loading = Timer::default();
        let m = ui.global::<Media>();
        m.set_picture_open(false);
        m.set_picture(Image::default());
    }

    fn play(&mut self, ui: &FilesWindow) {
        let Some(path) = self.songs.current().map(Path::to_path_buf) else { return };
        // the old one goes quiet first
        self.song = None;
        let info = taunus_player::info(&path);
        let m = ui.global::<Media>();
        m.set_song_title(info.title.as_str().into());
        m.set_song_artist(info.artist.as_str().into());
        m.set_song_length(text::clock(info.duration).into());
        m.set_song_error("".into());
        m.set_song_open(true);
        self.song = Some(Song {
            player: Player::start(&path),
            info,
            busy: Some(taunus_core::lifecycle::busy()),
        });
        self.update(ui);
    }

    fn update(&mut self, ui: &FilesWindow) {
        let m = ui.global::<Media>();
        let Some(song) = &mut self.song else { return };
        let s = song.player.status();
        if s.ended {
            if self.songs.step(1) {
                return self.play(ui);
            }
            song.busy = None;
        }
        let stopped = s.paused || s.ended || s.error.is_some();
        match (stopped, &song.busy) {
            (true, Some(_)) => song.busy = None,
            (false, None) => song.busy = Some(taunus_core::lifecycle::busy()),
            _ => {}
        }
        m.set_playing(!stopped);
        m.set_song_time(text::clock(s.position).into());
        if !m.get_seeking() {
            m.set_progress((s.position / song.info.duration.max(1.0)).clamp(0.0, 1.0) as f32);
        }
        if s.error.is_some() {
            m.set_song_error(t!("files.cant-play").into());
        }
    }

    fn toggle(&mut self, ui: &FilesWindow) {
        let Some(song) = &self.song else { return };
        let s = song.player.status();
        if s.ended || s.error.is_some() {
            return self.play(ui);
        }
        song.player.pause(!s.paused);
    }

    fn stop(&mut self, ui: &FilesWindow) {
        self.song = None;
        ui.global::<Media>().set_song_open(false);
    }

    /// A tapped picture or sound.
    pub fn open(&mut self, ui: &FilesWindow, kind: Kind, list: List) {
        match kind {
            Kind::Picture => {
                self.pictures = list;
                self.picture(ui);
            }
            Kind::Sound => {
                self.songs = list;
                self.play(ui);
            }
        }
    }

    /// Back closes the picture first.
    pub fn back(&mut self, ui: &FilesWindow) -> bool {
        let open = ui.global::<Media>().get_picture_open();
        if open {
            self.close_picture(ui);
        }
        open
    }
}

pub fn wire(ui: &FilesWindow, control: &control::Shared) {
    let show = control.borrow().show.clone();
    let m = ui.global::<Media>();
    macro_rules! on {
        ($set:ident, |$ui:ident, $s:ident $(, $arg:ident)*| $body:block) => {{
            let (weak, show) = (ui.as_weak(), show.clone());
            m.$set(move |$($arg),*| {
                let $ui = weak.unwrap();
                let $s = &mut *show.borrow_mut();
                $body
            });
        }};
    }
    on!(on_close_picture, |ui, s| { s.close_picture(&ui) });
    on!(on_step_picture, |ui, s, by| {
        if s.pictures.step(by) {
            s.picture(&ui);
        }
    });
    on!(on_step_song, |ui, s, by| {
        if s.songs.step(by) {
            s.play(&ui);
        }
    });
    on!(on_toggle, |ui, s| { s.toggle(&ui) });
    on!(on_stop, |ui, s| { s.stop(&ui) });
    on!(on_seek, |ui, s, part| {
        if let Some(song) = &s.song {
            song.player.seek(f64::from(part) * song.info.duration);
        }
        s.update(&ui);
    });
    // weak: the timer lives in the state it reads
    let (weak, state) = (ui.as_weak(), Rc::downgrade(&show));
    show.borrow().tick.start(TimerMode::Repeated, TICK, move || {
        let (Some(ui), Some(state)) = (weak.upgrade(), state.upgrade()) else { return };
        if let Ok(mut s) = state.try_borrow_mut() {
            s.update(&ui);
        };
    });
}
