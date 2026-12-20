//! An organizer can point at a network share. Directory enumeration and
//! opening its change notification must never be part of GPUI rendering.
use super::*;
use crate::native::changes::DirectoryWatch;

#[derive(Default)]
pub(crate) struct Folder {
    pub entries: shell::Listing,
    watch: Option<DirectoryWatch>,
    reading: bool,
    retry: Option<Instant>,
}

impl Folder {
    fn begin(&mut self, force: bool, now: Instant) -> bool {
        if self.reading {
            return false;
        }
        if !force {
            if self.retry.is_some_and(|until| now < until) {
                return false;
            }
            if self.watch.as_ref().and_then(DirectoryWatch::dirty) == Some(false) {
                return false;
            }
        }
        self.reading = true;
        true
    }
    fn finish(
        &mut self,
        read: std::io::Result<shell::Listing>,
        watch: Option<DirectoryWatch>,
        now: Instant,
    ) -> bool {
        self.reading = false;
        // A disconnected share shouldn't empty the user's organizer.
        self.watch = watch.filter(|_| read.is_ok());
        self.retry = self.watch.is_none().then(|| now + Duration::from_secs(12));
        if let Ok(entries) = read
            && entries != self.entries
        {
            self.entries = entries;
            true
        } else {
            false
        }
    }
}

impl Desktop {
    pub(crate) fn board_directory(&self, path: &str) -> bool {
        self.files.directories.contains(path)
            || self
                .mapped_boxes
                .values()
                .any(|f| f.entries.directories.contains(path))
    }

    pub(crate) fn refresh_boxes(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.layout.mac_mode || self.layout.organizer.groups.is_empty() {
            self.mapped_boxes.retain(|_, f| f.reading);
            return;
        }
        let folders: HashSet<_> = self
            .layout
            .organizer
            .groups
            .iter()
            .filter(|g| !g.folder.is_empty() && self.layout.boxes.iter().any(|b| b.name == g.name))
            .map(|g| g.folder.clone())
            .collect();
        self.mapped_boxes
            .retain(|key, f| f.reading || folders.contains(key));
        for path in folders {
            if !self
                .mapped_boxes
                .entry(path.clone())
                .or_default()
                .begin(force, Instant::now())
            {
                continue;
            }
            cx.spawn(async move |weak, cx| {
                let (path, watch, entries) = cx
                    .background_spawn(async move {
                        // Arm first so a change during enumeration triggers a follow-up.
                        let dir = Path::new(&path);
                        let watch = DirectoryWatch::open(dir);
                        let read = shell::listing(dir);
                        (path, watch, read)
                    })
                    .await;
                let _ = weak.update(cx, |d, cx| {
                    if let Some(state) = d.mapped_boxes.get_mut(&path)
                        && state.finish(entries, watch, Instant::now())
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DirectoryWatch, Duration, Folder, Instant, shell};
    use std::fs;
    #[test]
    fn organizer_tracks_renames_and_retains_last_listing_during_a_disconnect() {
        let root = std::env::temp_dir().join(format!(
            "mac-desktop-watch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let dir = root.join("folder.with.extension");
        let file = root.join("no-extension");
        let renamed = root.join("renamed");
        fs::create_dir(&dir).unwrap();
        fs::write(&file, []).unwrap();
        let mut f = Folder::default();
        let now = Instant::now();
        assert!(f.begin(false, now));
        assert!(!f.begin(true, now));
        let watch = DirectoryWatch::open(&root).unwrap();
        assert!(f.finish(shell::listing(&root), Some(watch), now));
        assert!(
            f.entries
                .directories
                .contains(&dir.to_string_lossy().to_string())
        );
        assert_eq!(f.entries.directories.len(), 1);
        assert_eq!(f.entries.items.len(), 2);
        assert!(!f.begin(false, now));
        fs::rename(&file, &renamed).unwrap();
        let start = Instant::now();
        while !f.begin(false, Instant::now()) {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(f.finish(shell::listing(&root), DirectoryWatch::open(&root), now));
        assert!(f.entries.items.iter().any(|e| e.name == "renamed"));
        assert!(f.begin(true, now));
        assert!(!f.finish(Err(std::io::ErrorKind::NotConnected.into()), None, now));
        assert_eq!(f.entries.items.len(), 2);
        assert!(!f.begin(false, now));
        assert!(f.begin(false, now + Duration::from_secs(13)));
        fs::remove_file(renamed).unwrap();
        fs::remove_dir(dir).unwrap();
        assert!(f.finish(shell::listing(&root), None, now));
        assert!(f.entries.items.is_empty());
        fs::remove_dir(root).unwrap();
    }
}
