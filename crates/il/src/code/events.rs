use super::{config::Config, files::excluded};
use kqueue::{EventFilter, FilterFlag, Ident, Watcher};
use std::{
    collections::{BTreeSet, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

const VNODE: EventFilter = EventFilter::EVFILT_VNODE;
const MAX_WATCHES: usize = 8192;

// FSEvents can arrive after the next CLI call. Vnode notifications are available as soon as a write completes.
pub struct Events {
    watcher: Watcher,
    paths: HashSet<PathBuf>,
    limit: usize,
}
impl Events {
    pub fn new(root: &Path, files: &BTreeSet<PathBuf>, cfg: &Config) -> io::Result<Self> {
        let mut events = Self {
            watcher: Watcher::new()?,
            // Keep half of the descriptor budget available to IPC and language servers.
            limit: MAX_WATCHES.min(rlimit::Resource::NOFILE.get()?.0 as usize / 2),
            paths: HashSet::new(),
        };
        let mut sources = vec![];
        for path in files.iter().filter(|f| {
            cfg.servers
                .iter()
                .any(|s| s.lang(f).is_some() || s.build(f))
        }) {
            sources.push(path);
            for ancestor in path
                .ancestors()
                .skip(1)
                .take_while(|dir| dir.starts_with(root))
            {
                if events.paths.contains(ancestor) {
                    break;
                }
                events.add(ancestor)?;
            }
        }
        for source in sources {
            events.add(source)?;
        }
        events.watcher.watch()?;
        Ok(events)
    }
    fn add(&mut self, path: &Path) -> io::Result<()> {
        if self.paths.len() >= self.limit || self.paths.contains(path) {
            return Ok(());
        }
        let flags = FilterFlag::NOTE_WRITE | FilterFlag::NOTE_DELETE | FilterFlag::NOTE_RENAME;
        match self.watcher.add_filename(path, VNODE, flags) {
            Ok(()) => {
                self.paths.insert(path.into());
                Ok(())
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    pub fn collect(
        &mut self,
        files: &BTreeSet<PathBuf>,
        pending: &mut HashSet<PathBuf>,
    ) -> io::Result<()> {
        let mut dirs = HashSet::new();
        while let Some(event) = self.watcher.poll(None) {
            let Ident::Filename(_, name) = event.ident else {
                continue;
            };
            let path = PathBuf::from(name);
            if path.is_dir() {
                dirs.insert(path);
            } else {
                pending.insert(path);
            }
        }
        for dir in dirs {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                if !excluded(Path::new(&entry.file_name()))
                    && !files.contains(&entry.path())
                    && !self.paths.contains(&entry.path())
                {
                    pending.insert(entry.path());
                }
            }
        }
        Ok(())
    }
    pub fn refresh(&mut self, paths: &HashSet<PathBuf>, cfg: &Config) -> io::Result<()> {
        let mut added = false;
        for path in paths {
            if self.paths.remove(path) {
                self.watcher.remove_filename(path, VNODE)?;
            }
            if path.is_dir()
                || path.is_file()
                    && cfg
                        .servers
                        .iter()
                        .any(|s| s.lang(path).is_some() || s.build(path))
            {
                self.add(path)?;
                added = true;
            }
        }
        if added {
            self.watcher.watch()?
        }
        Ok(())
    }
}
