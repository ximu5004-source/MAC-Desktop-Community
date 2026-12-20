use super::{Picture, Queue};
use gpui::AnyWindowHandle;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

enum State {
    Ready,
    Loading,
    Retry(Instant),
}

struct Entry {
    picture: Option<Picture>,
    state: State,
    waiting: Vec<AnyWindowHandle>,
}
impl Entry {
    fn watch(&mut self, source: Option<AnyWindowHandle>) {
        if let Some(window) = source
            && matches!(self.state, State::Loading)
            && !self.waiting.contains(&window)
        {
            self.waiting.push(window);
        }
    }
}

#[derive(Default)]
pub struct IconCache {
    entries: HashMap<String, Entry>,
    pending: std::collections::VecDeque<String>,
    source: Option<AnyWindowHandle>,
}
impl IconCache {
    #[cfg(test)]
    pub(crate) fn verify_shared_requests(windows: &[AnyWindowHandle]) {
        let (tx, rx) = Queue::recording();
        let mut icons = Self::default();
        let path = "sample.exe";
        icons.prime(vec![path.into(), "preload.exe".into()], 2, &tx);
        for &window in windows {
            icons.drawing(Some(window));
            for _ in 0..20 {
                assert!(icons.request(path, &tx).is_none());
            }
        }
        icons.drawing(None);
        assert_eq!(rx.try_iter().count(), 2);
        let art = super::SystemIcon::Finder.image();
        assert!(
            icons
                .loaded("preload.exe".into(), Some(art.clone()))
                .is_empty()
        );
        assert_eq!(icons.loaded(path.into(), Some(art.clone())), windows);
        assert!(icons.loaded(path.into(), None).is_empty());
        assert!(std::sync::Arc::ptr_eq(
            &icons.request(path, &tx).unwrap(),
            &art
        ));
    }

    /// During a frame, register only the windows that actually draw an icon.
    /// Prefetches outside a frame do not wake every surface when they finish.
    pub fn drawing(&mut self, source: Option<AnyWindowHandle>) {
        self.source = source;
    }
    /// Use the normal queue for the first page, then trickle in the rest.
    /// A visible Dock or tray icon can cut ahead of the remaining pages.
    pub fn prime(&mut self, mut paths: Vec<String>, capacity: usize, queue: &Queue) {
        paths.truncate(256);
        for path in paths.iter().take(capacity) {
            self.request(path, queue);
        }
        self.pending = paths.into_iter().skip(capacity).collect();
    }
    pub fn prefetch(&mut self, queue: &Queue) {
        if self.pending.is_empty() {
            return;
        }
        let in_flight = self
            .entries
            .values()
            .filter(|e| matches!(e.state, State::Loading))
            .take(20)
            .count();
        for _ in in_flight..20 {
            let Some(path) = self.pending.pop_front() else {
                break;
            };
            self.request(&path, queue);
        }
    }
    pub fn refresh(&mut self) {
        let now = Instant::now();
        self.entries.retain(|_, item| match item.state {
            State::Loading => true,
            State::Ready => {
                item.state = State::Retry(now);
                true
            }
            State::Retry(_) => {
                item.state = State::Retry(now);
                item.picture.is_some()
            }
        });
    }
    pub fn loaded(&mut self, path: String, picture: Option<Picture>) -> Vec<AnyWindowHandle> {
        let Some(entry) = self.entries.get_mut(&path) else {
            return Vec::new();
        };
        if let Some(picture) = picture {
            entry.picture = Some(picture);
            entry.state = State::Ready;
        } else {
            entry.state = State::Retry(Instant::now() + Duration::from_secs(10));
        }
        std::mem::take(&mut entry.waiting)
    }
    pub fn request(&mut self, path: &str, queue: &Queue) -> Option<Picture> {
        let now = Instant::now();
        if let Some(item) = self.entries.get_mut(path) {
            if matches!(item.state,State::Retry(at) if at<=now)
                && queue.send(path.to_owned()).is_ok()
            {
                item.state = State::Loading;
            }
            item.watch(self.source);
            if let Some(pic) = &item.picture {
                return Some(pic.clone());
            }
        } else if queue.send(path.to_owned()).is_ok() {
            self.entries.insert(
                path.to_owned(),
                Entry {
                    picture: None,
                    state: State::Loading,
                    waiting: self.source.into_iter().collect(),
                },
            );
        }
        let alternate = if let Some(original) = path.strip_prefix("plain:") {
            self.entries.get_mut(original)?
        } else {
            self.entries.get_mut(&format!("plain:{path}"))?
        };
        alternate.watch(self.source);
        alternate.picture.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::SystemIcon;
    use std::sync::Arc;

    #[test]
    fn prefetch_has_a_bounded_backlog_and_deduplicates_live_requests() {
        let (tx, rx) = Queue::recording();
        let mut icons = IconCache::default();
        icons.prime((0..2500).map(|i| i.to_string()).collect(), 12, &tx);
        assert_eq!(rx.try_iter().count(), 12);
        icons.prefetch(&tx);
        assert_eq!(rx.try_iter().count(), 8);
        icons.prefetch(&tx);
        assert!(rx.try_recv().is_err());
        icons.request("198", &tx);
        assert_eq!(rx.try_recv().as_deref(), Ok("198"));
        for i in 0..20 {
            icons.loaded(i.to_string(), None);
        }
        icons.prefetch(&tx);
        assert_eq!(rx.try_iter().count(), 19);
        assert!(icons.entries.len() + icons.pending.len() <= 257);
    }

    #[test]
    fn refresh_keeps_last_good_image_while_loading_and_after_transient_failure() {
        let (tx, rx) = Queue::recording();
        let mut icons = IconCache::default();
        let path = "Client.exe";
        assert!(icons.request(path, &tx).is_none());
        let first = SystemIcon::Finder.image();
        icons.loaded(rx.recv().unwrap(), Some(first.clone()));
        icons.refresh();
        for _ in 0..3 {
            assert!(Arc::ptr_eq(&icons.request(path, &tx).unwrap(), &first));
        }
        icons.loaded(rx.recv().unwrap(), None);
        assert!(Arc::ptr_eq(&icons.request(path, &tx).unwrap(), &first));
        assert!(rx.try_recv().is_err());
        assert!(Arc::ptr_eq(
            &icons.request("plain:Client.exe", &tx).unwrap(),
            &first
        ));
        let other = SystemIcon::Settings.image();
        icons.loaded(rx.recv().unwrap(), Some(other.clone()));
        assert!(Arc::ptr_eq(
            &icons.request("plain:Client.exe", &tx).unwrap(),
            &other
        ));
        icons.entries.get_mut(path).unwrap().state = State::Retry(Instant::now());
        assert!(icons.request(path, &tx).is_some());
        assert_eq!(rx.try_recv().unwrap(), path);
    }
}
