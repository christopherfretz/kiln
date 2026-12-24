//! Header search: the [`IncludeResolver`] that finds headers the way
//! clang 19's `HeaderSearch::LookupFile` does, over a [`SearchList`] and a
//! [`HeaderFs`]. See `spec/pp.md` "Header search".
//!
//! - An absolute name is opened as is (`#include_next` of one fails).
//! - A `"..."` include (not `#include_next` from a searched header) first
//!   tries the includer's directory, named as clang names it
//!   (`parent(includer)/name`, `./name` for a file without a directory
//!   part); the header inherits the includer's characteristic and has no
//!   search index.
//! - Then the search list from index 0 (`"..."`), from
//!   [`SearchList::angled_start`] (`<...>`) or after the includer's index
//!   (`#include_next`); the header is named `dir/name` and takes the
//!   directory's characteristic.
//! - `#embed` (clang `LookupEmbedFile`): an absolute name as is; for
//!   `"..."` the includer's directory, then the working directory; then
//!   the `--embed-dir` directories.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kiln_source::{FileId, SourceManager};

use crate::include::{
    EmbedData, EmbedRequest, IncludeKind, IncludeRequest, IncludeResolver, ResolvedInclude,
    ResolvedSkippedHeader, SkippedDroppedDirReason, SkippedIncludeLookup, SkippedLookupResult,
    SkippedProbeEntry, SkippedProbeLog, SkippedProbeOrigin, SkippedProbeOutcome,
};
use crate::lookups::{Found, Lookup, LookupForm, LookupLog, Recorder};
use crate::search::{
    Characteristic, DirGroup, HeaderFs, SearchList, SkippedFsProbe, SkippedHeaderFs, join_path,
    parent_dir, suggest_include_name,
};

/// Something header search found that the `-M` dependency output wants
/// but the preprocessor's file-change callbacks do not see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchEvent<'s> {
    /// `__has_include` / `__has_include_next` found `file`.
    HasInclude {
        /// The header.
        file: FileId,
        /// The path it was found by ([`ResolvedInclude::path`]).
        path: &'s str,
        /// Its characteristic.
        characteristic: Characteristic,
    },
    /// `#embed` / `__has_embed` found the resource at `path`.
    Embed {
        /// The resource's name as found.
        path: &'s str,
        /// `__has_embed`: only the resource's existence and emptiness
        /// were asked ([`EmbedRequest::query_only`]).
        query_only: bool,
        /// The whole resource as read (before `offset` / `limit`), in a
        /// shared buffer so observers that want the bytes can `Arc::clone`
        /// without copying.
        bytes: &'s Arc<[u8]>,
    },
}

/// An observer of [`SearchEvent`]s.
pub type SearchObserver = Box<dyn FnMut(&SourceManager, SearchEvent<'_>)>;

/// Whether a recorded lookup came from a live directive/query or a skipped-group
/// inclusion probe (`IncludeResolver::probe_skipped`, WP-5196).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LookupSource {
    Live,
    SkippedProbe,
}

/// Parameters identifying an include-style lookup recorded in [`LookupLog`].
#[derive(Clone, Copy)]
struct IncludeLookupKey<'a> {
    next: bool,
    name: &'a str,
    angled: bool,
    includer: Option<FileId>,
    lookup_from: Option<u32>,
    source: LookupSource,
}

/// Resolution outcome of an include-style lookup recorded in [`LookupLog`].
#[derive(Clone, Copy)]
enum IncludeLookupFound {
    /// Not found.
    Missing,
    /// Found relative to the includer or at an absolute name.
    Direct,
    /// Found in search directory `index`.
    Dir(u32),
}

/// Cached path resolution state for [`HeaderSearch`].
#[derive(Clone, Copy, Debug)]
enum CacheEntry {
    /// The path does not name a regular file (or could not be opened).
    Missing,
    /// Identified by `stat` only (zero bytes read, zero loc space); a live
    /// `#include` still loads its bytes via [`HeaderFs::open`].
    Identified(FileId),
    /// Loaded into the [`SourceManager`] with bytes and file location space.
    Loaded(FileId),
}

/// clang-compatible header search.
pub struct HeaderSearch<F: HeaderFs> {
    fs: F,
    list: SearchList,
    embed_dirs: Vec<String>,
    /// Path tried -> cached state (clang `FileManager::SeenFileEntries`).
    cache: HashMap<String, CacheEntry>,
    /// Directory path -> whether it exists (clang
    /// `FileManager::SeenDirEntries`): a header under a missing directory
    /// is not looked for.
    dirs: HashMap<String, bool>,
    /// `(name, first search index)` -> the index the search found it at,
    /// `None` when it failed (clang `HeaderSearch::LookupFileCache`).
    lookups: HashMap<(String, usize), Option<usize>>,
    /// Separate lookup cache for [`IncludeResolver::probe_skipped`] so
    /// skipped-group probes never perturb live [`Self::lookups`].
    probe_lookups: HashMap<(String, usize), Option<usize>>,
    /// Directory path (with its trailing `/`) -> what kiln knows of its
    /// entries, to answer repeated misses in it without a system call.
    listings: HashMap<String, Listing>,
    /// clang `HeaderFileInfo::DirInfo`: how each header was last found.
    dir_info: HashMap<FileId, Characteristic>,
    observer: Option<SearchObserver>,
    /// The lookup log being recorded ([`Self::record_lookups`]).
    recorder: Option<Recorder>,
}

impl<F: HeaderFs> std::fmt::Debug for HeaderSearch<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeaderSearch").field("list", &self.list).finish_non_exhaustive()
    }
}

impl<F: HeaderFs> HeaderSearch<F> {
    /// Header search over `list` through `fs`.
    pub fn new(fs: F, list: SearchList) -> HeaderSearch<F> {
        HeaderSearch {
            fs,
            list,
            embed_dirs: Vec::new(),
            cache: HashMap::new(),
            dirs: HashMap::new(),
            lookups: HashMap::new(),
            probe_lookups: HashMap::new(),
            listings: HashMap::new(),
            dir_info: HashMap::new(),
            observer: None,
            recorder: None,
        }
    }

    /// Sets the `--embed-dir` directories (searched by `#embed` after the
    /// includer's and the working directory).
    #[must_use]
    pub fn with_embed_dirs(mut self, dirs: Vec<String>) -> HeaderSearch<F> {
        self.embed_dirs = dirs;
        self
    }

    /// Installs an observer for `__has_include` and `#embed` lookups.
    pub fn set_observer(&mut self, o: SearchObserver) {
        self.observer = Some(o);
    }

    /// Records every lookup from now on in a [`LookupLog`] (WP-1403,
    /// spec/pp.md "Lookup log"), which
    /// [`IncludeResolver::take_lookup_log`] hands over.
    pub fn record_lookups(&mut self) {
        let mut r = Recorder::default();
        r.start(&self.list, &self.embed_dirs);
        self.recorder = Some(r);
    }

    /// Records the lookup `req` and its result `r`. An absolute name
    /// (WP-2620) is recorded with no includer's directory and, found,
    /// as [`Found::Absolute`]: it is opened as is; an `_next` form that
    /// continues after a directory finds none, and is recorded as
    /// [`LookupForm::Next`].
    ///
    /// Out of line for the profile-guided build of kiln (WP-6225): `r` is
    /// then a pointer that can be null, and `lookup_index` is read after the
    /// test for `None` only. Inlined into [`IncludeResolver::resolve`], LLVM
    /// reads it before that test, as the condition of a `select`. That is
    /// right for the program, but the profile instrumentation adds each
    /// condition to a counter, and for `None` the field was never written
    /// (`docs/KNOWN_ISSUES.md` "Profile counters").
    #[inline(never)]
    fn record(&mut self, sm: &SourceManager, req: &IncludeRequest, r: Option<&ResolvedInclude>) {
        let next = matches!(req.kind, IncludeKind::IncludeNext | IncludeKind::HasIncludeNext);
        let found = match r {
            None => IncludeLookupFound::Missing,
            Some(r) => r.lookup_index.map_or(IncludeLookupFound::Direct, IncludeLookupFound::Dir),
        };
        self.record_include_lookup(
            sm,
            IncludeLookupKey {
                next,
                name: &req.name,
                angled: req.angled,
                includer: req.includer,
                lookup_from: req.lookup_from,
                source: LookupSource::Live,
            },
            found,
        );
    }

    /// Records an include-style lookup (live `#include`/`#import`/`__has_include`
    /// or a skipped-group probe via [`IncludeResolver::probe_skipped`], WP-5181,
    /// WP-5196).
    fn record_include_lookup(
        &mut self,
        sm: &SourceManager,
        key: IncludeLookupKey<'_>,
        found: IncludeLookupFound,
    ) {
        let Some(rec) = self.recorder.as_mut() else { return };
        let skipped_probe = key.source == LookupSource::SkippedProbe;
        let from = if key.next { key.lookup_from } else { None };
        let after = from.and_then(|i| self.list.dirs().get(i as usize)).map(|d| rec.dir(&d.path));
        if key.name.starts_with('/') {
            rec.add(Lookup {
                name: key.name.to_owned(),
                form: if from.is_some() { LookupForm::Next } else { LookupForm::Include },
                angled: key.angled,
                includer: None,
                after,
                found: match found {
                    IncludeLookupFound::Missing => Found::Missing,
                    IncludeLookupFound::Direct | IncludeLookupFound::Dir(_) => Found::Absolute,
                },
                skipped_probe,
            });
            return;
        }
        let includer = (!key.angled && from.is_none())
            .then(|| rec.dir(key.includer.map_or(".", |f| parent_dir(sm.include_search_name(f)))));
        let found = match found {
            IncludeLookupFound::Missing => Found::Missing,
            IncludeLookupFound::Direct => Found::Includer,
            IncludeLookupFound::Dir(i) => match self.list.dirs().get(i as usize) {
                Some(d) => Found::Dir { dir: rec.dir(&d.path), characteristic: d.characteristic },
                None => Found::Includer,
            },
        };
        let form = if after.is_some() { LookupForm::Next } else { LookupForm::Include };
        rec.add(Lookup {
            name: key.name.to_owned(),
            form,
            angled: key.angled,
            includer,
            after,
            found,
            skipped_probe,
        });
    }

    /// Records the embed lookup `req` and the path it read, if any, with
    /// its position in the `--embed-dir` list when it was found there (an
    /// absolute name with no includer's directory: it is read as is).
    fn record_embed(
        &mut self,
        sm: &SourceManager,
        req: &EmbedRequest,
        path: Option<(&str, Option<u32>)>,
    ) {
        self.record_embed_lookup(sm, &req.name, req.angled, req.includer, path, LookupSource::Live);
    }

    /// Records an `#embed` / `__has_embed` or skipped `#embed` probe lookup
    /// (WP-5181, WP-5196) without reading the file.
    fn record_embed_lookup(
        &mut self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        includer: Option<FileId>,
        path: Option<(&str, Option<u32>)>,
        source: LookupSource,
    ) {
        let Some(rec) = self.recorder.as_mut() else { return };
        let includer = if angled || name.starts_with('/') {
            None
        } else {
            includer.map(|f| rec.dir(parent_dir(sm.include_search_name(f))))
        };
        let found = match path {
            None => Found::Missing,
            Some((_, Some(index))) => Found::EmbedDir { index },
            Some((p, None)) => Found::Embed { path: p.to_owned() },
        };
        rec.add(Lookup {
            name: name.to_owned(),
            form: LookupForm::Embed,
            angled,
            includer,
            after: None,
            found,
            skipped_probe: source == LookupSource::SkippedProbe,
        });
    }

    /// The file system it searches.
    pub fn fs(&self) -> &F {
        &self.fs
    }

    /// The search list.
    pub fn search_list(&self) -> &SearchList {
        &self.list
    }

    /// How `file` was found (user if it was not found by this search).
    pub fn characteristic(&self, file: FileId) -> Characteristic {
        self.dir_info.get(&file).copied().unwrap_or_default()
    }

    fn open(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        match self.cache.get(path).copied() {
            Some(CacheEntry::Loaded(id)) => return Some(id),
            Some(CacheEntry::Missing) => return None,
            Some(CacheEntry::Identified(_)) | None => {}
        }
        let r = self.fs.open(sm, path);
        self.cache.insert(path.to_owned(), r.map_or(CacheEntry::Missing, CacheEntry::Loaded));
        r
    }

    /// Identify-only lookup (zero content bytes read and zero loc space
    /// consumed): reuses any already-loaded or already-identified entry
    /// in `self.cache`.
    fn identify(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        match self.cache.get(path).copied() {
            Some(CacheEntry::Loaded(id) | CacheEntry::Identified(id)) => return Some(id),
            Some(CacheEntry::Missing) => return None,
            None => {}
        }
        let r = self.fs.identify(sm, path);
        self.cache.insert(path.to_owned(), r.map_or(CacheEntry::Missing, CacheEntry::Identified));
        r
    }

    /// Whether the directory `path` exists, asked once per path.
    fn dir_exists(&mut self, path: &str) -> bool {
        if let Some(&r) = self.dirs.get(path) {
            return r;
        }
        let r = self.fs.is_dir(path);
        self.dirs.insert(path.to_owned(), r);
        r
    }

    /// The file `name` in the existing directory `dir`, opened (when `load`)
    /// or identified by `stat` (when `!load`) only when every directory `name`
    /// passes through exists (clang `FileManager::getFileRef` checks the
    /// parent directory first; kiln checks each intermediate one, outermost
    /// first, so `dir/boost/x` missing rules out every header under it with
    /// one `stat`). Each component is first looked up in its directory's
    /// listing, if that was read ([`Listing`]).
    fn resolve_in(
        &mut self,
        sm: &SourceManager,
        dir: &str,
        name: &str,
        load: bool,
    ) -> Option<FileId> {
        let path = join_path(dir, name);
        match self.cache.get(&path).copied() {
            Some(CacheEntry::Loaded(id)) => return Some(id),
            Some(CacheEntry::Identified(id)) => {
                return if load { self.open(sm, &path) } else { Some(id) };
            }
            Some(CacheEntry::Missing) => return None,
            None => {}
        }
        let mut start = path.len() - name.len();
        loop {
            let end = path[start..].find('/').map(|i| start + i);
            let last = end.is_none();
            let end = end.unwrap_or(path.len());
            let (parent, leaf) = (&path[..start], &path[start..end]);
            if self.listed(parent, leaf) == Some(false) {
                self.cache.insert(path, CacheEntry::Missing);
                return None;
            }
            if last {
                let r = if load { self.open(sm, &path) } else { self.identify(sm, &path) };
                if r.is_none() {
                    self.note_miss(start, &path);
                }
                return r;
            }
            if !leaf.is_empty() && !self.dir_exists(&path[..end]) {
                self.note_miss(start, &path);
                self.cache.insert(path, CacheEntry::Missing);
                return None;
            }
            start = end + 1;
        }
    }

    fn open_in(&mut self, sm: &SourceManager, dir: &str, name: &str) -> Option<FileId> {
        self.resolve_in(sm, dir, name, true)
    }

    fn identify_in(&mut self, sm: &SourceManager, dir: &str, name: &str) -> Option<FileId> {
        self.resolve_in(sm, dir, name, false)
    }

    /// Whether the listing of `parent` (a directory path ending in `/`)
    /// has `leaf`; `None` when that is not known.
    fn listed(&self, parent: &str, leaf: &str) -> Option<bool> {
        if !listable(parent, leaf) {
            return None;
        }
        let entries = self.listings.get(parent)?.entries.as_ref()?;
        Some(entries.contains(&leaf.to_ascii_lowercase()))
    }

    /// Notes that the component of `path` starting at `start` is missing
    /// from its directory, `path[..start]`; reads the directory's listing
    /// on its [`LIST_AFTER_MISSES`]th miss.
    fn note_miss(&mut self, start: usize, path: &str) {
        let parent = &path[..start];
        let leaf = path[start..].split('/').next().unwrap_or("");
        if !listable(parent, leaf) {
            return;
        }
        let listing = self.listings.entry(parent.to_owned()).or_default();
        if listing.entries.is_some() || listing.misses >= LIST_AFTER_MISSES {
            return;
        }
        listing.misses += 1;
        if listing.misses == LIST_AFTER_MISSES {
            let dir = if parent.len() > 1 { &parent[..parent.len() - 1] } else { parent };
            listing.entries = Listing::read(&mut self.fs, dir);
        }
    }

    /// clang `HeaderSearch::LookupFile`.
    fn lookup(&mut self, sm: &SourceManager, req: &IncludeRequest) -> Option<ResolvedInclude> {
        let next = matches!(req.kind, IncludeKind::IncludeNext | IncludeKind::HasIncludeNext);
        let from = if next { req.lookup_from } else { None };
        let name = req.name.as_str();
        if name.starts_with('/') {
            if from.is_some() {
                return None;
            }
            let file = self.open(sm, name)?;
            let ch = self.characteristic(file);
            return Some(resolved(file, None, ch, name.to_owned()));
        }
        if !req.angled && from.is_none() {
            // The includer's directory (the working directory for the
            // predefines buffer).
            let dir = req.includer.map_or(".", |f| parent_dir(sm.include_search_name(f)));
            if let Some(file) = self.open_in(sm, dir, name) {
                let ch = req.includer.map_or(Characteristic::User, |f| self.characteristic(f));
                self.dir_info.insert(file, ch);
                return Some(resolved(file, None, ch, join_path(dir, name)));
            }
        }
        let start = match from {
            Some(i) => i as usize + 1,
            None if req.angled => self.list.angled_start(),
            None => 0,
        };
        let key = (name.to_owned(), start);
        let hit = if let Some(&hit) = self.lookups.get(&key) {
            hit
        } else {
            let hit = self.search(sm, start, name);
            self.lookups.insert(key, hit);
            hit
        };
        let i = hit?;
        let path = join_path(&self.list.dirs()[i].path, name);
        let file = self.open(sm, &path)?;
        let ch = self.list.dirs()[i].characteristic;
        self.dir_info.insert(file, ch);
        Some(resolved(file, u32::try_from(i).ok(), ch, path))
    }

    /// The index of the first search directory from `start` holding `name`.
    fn search(&mut self, sm: &SourceManager, start: usize, name: &str) -> Option<usize> {
        for i in start..self.list.dirs().len() {
            let dir = self.list.dirs()[i].path.clone();
            if self.open_in(sm, &dir, name).is_some() {
                return Some(i);
            }
        }
        None
    }

    /// Identify-only counterpart of [`Self::search`] for skipped-group probes.
    fn search_identify(&mut self, sm: &SourceManager, start: usize, name: &str) -> Option<usize> {
        for i in start..self.list.dirs().len() {
            let dir = self.list.dirs()[i].path.clone();
            if self.identify_in(sm, &dir, name).is_some() {
                return Some(i);
            }
        }
        None
    }

    /// clang `Preprocessor::LookupEmbedFile`: the path of the resource.
    fn lookup_embed(
        &mut self,
        sm: &SourceManager,
        req: &EmbedRequest,
    ) -> Option<(String, Arc<[u8]>, Option<u32>)> {
        let name = req.name.as_str();
        if name.starts_with('/') {
            return self.fs.read(name).map(|b| (name.to_owned(), b, None));
        }
        // Each try with its `--embed-dir` index (`None`: not a directory
        // of the list).
        let mut tries: Vec<(String, Option<u32>)> = Vec::new();
        if !req.angled {
            if let Some(f) = req.includer {
                tries.push((join_path(parent_dir(sm.include_search_name(f)), name), None));
            }
            tries.push((name.to_owned(), None));
        }
        let dirs = self.embed_dirs.iter().enumerate();
        tries.extend(dirs.map(|(i, d)| (join_path(d, name), u32::try_from(i).ok())));
        tries.into_iter().find_map(|(p, i)| self.fs.read(&p).map(|b| (p, b, i)))
    }
}

/// Misses in one directory after which its listing is read: from then on
/// a name it does not have is a miss without a system call (reading a
/// directory costs about as much as four failed `open`s).
pub(crate) const LIST_AFTER_MISSES: u32 = 4;

/// What header search knows of a directory's entries.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    /// Failed opens in it so far.
    pub(crate) misses: u32,
    /// Its entry names, ASCII-lowercased, once read: a name not among
    /// them (compared ignoring ASCII case, so that a case-insensitive file
    /// system still finds `Foo.h` as `foo.h`) is not there. `None` until
    /// read, and for good when it could not be read or has a non-ASCII
    /// name (Unicode case folding and normalization are left to `open`).
    pub(crate) entries: Option<HashSet<String>>,
}

impl Listing {
    /// The entries of the directory `dir`, ASCII-lowercased, or `None`
    /// when it cannot be read or has a non-ASCII name.
    pub(crate) fn read(fs: &mut dyn HeaderFs, dir: &str) -> Option<HashSet<String>> {
        Listing::of(fs.list_dir(dir))
    }

    /// [`read`](Self::read) from the names a listing gave.
    pub(crate) fn of(names: Option<Vec<String>>) -> Option<HashSet<String>> {
        let names = names?;
        names
            .iter()
            .all(|n| n.is_ascii())
            .then(|| names.into_iter().map(|n| n.to_ascii_lowercase()).collect())
    }
}

/// Whether `leaf` may be looked up in the listing of `parent`: a plain
/// ASCII name (not `.`, `..` or empty) in a named directory.
pub(crate) fn listable(parent: &str, leaf: &str) -> bool {
    parent.ends_with('/') && !leaf.is_empty() && leaf != "." && leaf != ".." && leaf.is_ascii()
}

fn resolved(
    file: FileId,
    lookup_index: Option<u32>,
    ch: Characteristic,
    path: String,
) -> ResolvedInclude {
    ResolvedInclude {
        file,
        lookup_index,
        system: ch.is_system(),
        extern_c: ch == Characteristic::ExternCSystem,
        path: Some(path),
    }
}

impl<F: HeaderFs> IncludeResolver for HeaderSearch<F> {
    fn resolve(&mut self, sm: &SourceManager, req: &IncludeRequest) -> Option<ResolvedInclude> {
        let r = self.lookup(sm, req);
        self.record(sm, req, r.as_ref());
        let r = r?;
        if matches!(req.kind, IncludeKind::HasInclude | IncludeKind::HasIncludeNext)
            && let Some(o) = self.observer.as_mut()
        {
            let characteristic = self.dir_info.get(&r.file).copied().unwrap_or_default();
            let path = r.path.as_deref().unwrap_or_else(|| sm.file_name(r.file));
            o(sm, SearchEvent::HasInclude { file: r.file, path, characteristic });
        }
        Some(r)
    }

    fn capsule_includes_match(
        &mut self,
        sm: &SourceManager,
        capsule: &crate::bmi::Capsule,
        main: FileId,
    ) -> bool {
        let characteristics = self.dir_info.clone();
        let matches =
            crate::modules::capsule_inputs::live_includes_match(sm, capsule, main, |req| {
                let mut result = self.lookup(sm, req)?;
                result.path = self.requested_path(req, &result).or(result.path);
                Some(result)
            });
        self.dir_info = characteristics;
        matches
    }

    fn requested_path(&self, req: &IncludeRequest, result: &ResolvedInclude) -> Option<String> {
        let dir = self.list.dirs().get(result.lookup_index? as usize)?;
        Some(join_path(dir.requested_path()?, &req.name))
    }

    fn resolve_embed(&mut self, sm: &SourceManager, req: &EmbedRequest) -> Option<EmbedData> {
        let found = self.lookup_embed(sm, req);
        self.record_embed(sm, req, found.as_ref().map(|f| (f.0.as_str(), f.2)));
        let (path, all, lookup) = found?;
        if let Some(o) = self.observer.as_mut() {
            o(sm, SearchEvent::Embed { path: &path, query_only: req.query_only, bytes: &all });
        }
        let file = if req.need_file { self.identify(sm, &path) } else { None };
        let start = usize::try_from(req.offset.unwrap_or(0)).unwrap_or(usize::MAX).min(all.len());
        let rest = &all[start..];
        let len = req
            .limit
            .map_or(rest.len(), |l| usize::try_from(l).unwrap_or(usize::MAX).min(rest.len()));
        Some(EmbedData { bytes: rest[..len].to_vec(), path: Some(path), lookup, file })
    }

    fn probe_skipped(
        &mut self,
        sm: &SourceManager,
        kind: crate::record::IncKind,
        name: &str,
        angled: bool,
        includer: Option<FileId>,
        lookup_from: Option<u32>,
    ) -> crate::record::SkippedIncResolution {
        use crate::record::{IncKind, SkippedIncResolution};
        if kind == IncKind::Embed {
            let found = if name.starts_with('/') {
                self.identify(sm, name).map(|id| (id, name.to_owned(), None))
            } else {
                let mut hit = None;
                if !angled {
                    if let Some(f) = includer {
                        let dir = parent_dir(sm.include_search_name(f)).to_owned();
                        if let Some(id) = self.identify_in(sm, &dir, name) {
                            hit = Some((id, join_path(&dir, name), None));
                        }
                    }
                    if hit.is_none()
                        && let Some(id) = self.identify(sm, name)
                    {
                        hit = Some((id, name.to_owned(), None));
                    }
                }
                if hit.is_none() {
                    for i in 0..self.embed_dirs.len() {
                        let dir = self.embed_dirs[i].clone();
                        if let Some(id) = self.identify_in(sm, &dir, name) {
                            hit = Some((id, join_path(&dir, name), u32::try_from(i).ok()));
                            break;
                        }
                    }
                }
                hit
            };
            self.record_embed_lookup(
                sm,
                name,
                angled,
                includer,
                found.as_ref().map(|(_, p, idx)| (p.as_str(), *idx)),
                LookupSource::SkippedProbe,
            );
            return found.map_or(SkippedIncResolution::NotFound, |(id, _, _)| {
                SkippedIncResolution::Found(id)
            });
        }
        let next = kind == IncKind::IncludeNext;
        let from = if next { lookup_from } else { None };
        let found: Option<(FileId, IncludeLookupFound)> = if name.starts_with('/') {
            if from.is_some() {
                None
            } else {
                self.identify(sm, name).map(|file| (file, IncludeLookupFound::Direct))
            }
        } else if !angled
            && from.is_none()
            && let Some(file) = {
                let dir = includer
                    .map_or(".".to_owned(), |f| parent_dir(sm.include_search_name(f)).to_owned());
                self.identify_in(sm, &dir, name)
            }
        {
            Some((file, IncludeLookupFound::Direct))
        } else {
            let start = match from {
                Some(i) => i as usize + 1,
                None if angled => self.list.angled_start(),
                None => 0,
            };
            let key = (name.to_owned(), start);
            let hit = if let Some(&hit) =
                self.lookups.get(&key).or_else(|| self.probe_lookups.get(&key))
            {
                hit
            } else {
                let hit = self.search_identify(sm, start, name);
                self.probe_lookups.insert(key, hit);
                hit
            };
            hit.and_then(|i| {
                let path = join_path(&self.list.dirs()[i].path, name);
                self.identify(sm, &path).map(|file| {
                    let loc = u32::try_from(i)
                        .ok()
                        .map_or(IncludeLookupFound::Direct, IncludeLookupFound::Dir);
                    (file, loc)
                })
            })
        };
        self.record_include_lookup(
            sm,
            IncludeLookupKey {
                next,
                name,
                angled,
                includer,
                lookup_from,
                source: LookupSource::SkippedProbe,
            },
            found.map_or(IncludeLookupFound::Missing, |(_, loc)| loc),
        );
        found.map_or(SkippedIncResolution::NotFound, |(file, _)| SkippedIncResolution::Found(file))
    }

    fn take_lookup_log(&mut self) -> Option<LookupLog> {
        self.recorder.as_mut().map(Recorder::take)
    }

    fn record_module_probe(&mut self, path: &str, found: bool) {
        let Some(rec) = self.recorder.as_mut() else { return };
        rec.add(Lookup {
            name: path.to_owned(),
            form: LookupForm::Module,
            angled: false,
            includer: None,
            after: None,
            found: if found { Found::Absolute } else { Found::Missing },
            skipped_probe: false,
        });
    }

    fn suggest_include(
        &self,
        sm: &SourceManager,
        file: FileId,
        main_dir: Option<&str>,
    ) -> Option<String> {
        let cwd = sm.work_dir().current().ok()?;
        // The suggestion names a header of an imported unit, which clang 22
        // and 19 read back from the BMI as an absolute path and compare
        // with the search directories as written: a relative directory
        // never matches (the main file's directory is absolute there).
        let dirs = self
            .list
            .dirs()
            .iter()
            .filter(|d| d.path.starts_with('/'))
            .map(|d| (d.path.as_str(), d.characteristic.is_system()));
        Some(suggest_include_name(sm.file_name(file), dirs, main_dir, &cwd.to_string_lossy()))
    }

    fn skipped_include_lookup(&self) -> Option<Arc<dyn SkippedIncludeLookup>> {
        let fs = LoggingSkippedFs::new(self.fs.skipped_fs()?);
        Some(Arc::new(HeaderSearchSkippedLookup { fs, list: self.list.clone() }))
    }
}

/// Private logging wrapper around [`SkippedHeaderFs`] (WP-5477).
///
/// [`HeaderSearchSkippedLookup`] holds only this wrapper (never a raw
/// `Arc<dyn SkippedHeaderFs>`) and exposes no accessor to the underlying
/// filesystem, so every candidate probe passes through `probe_file` and is
/// recorded in `log`.
#[derive(Debug)]
struct LoggingSkippedFs {
    inner: Arc<dyn SkippedHeaderFs>,
    log: SkippedProbeLog,
}

impl LoggingSkippedFs {
    fn new(inner: Arc<dyn SkippedHeaderFs>) -> Self {
        Self { inner, log: SkippedProbeLog::new() }
    }

    fn probe_file(&self, sm: &SourceManager, path: &str, need_text: bool) -> SkippedFsProbe {
        let probe = self.inner.probe_file(sm, path, need_text);
        match &probe {
            SkippedFsProbe::Found { text, origin, identity, .. } => {
                self.log.record(
                    path,
                    *origin,
                    SkippedProbeOutcome::Found {
                        text_read: text.is_some(),
                        identity: identity.clone(),
                    },
                );
            }
            SkippedFsProbe::Missing { origin } => {
                self.log.record(path, *origin, SkippedProbeOutcome::Missing);
            }
            SkippedFsProbe::Opaque { origin, reason } => {
                self.log.record(path, *origin, SkippedProbeOutcome::Opaque(*reason));
            }
        }
        probe
    }

    fn record_dropped_dir(
        &self,
        path: &str,
        origin: SkippedProbeOrigin,
        reason: SkippedDroppedDirReason,
    ) {
        self.log.record(path, origin, SkippedProbeOutcome::DroppedSearchDir(reason));
    }

    fn snapshot(&self) -> Vec<SkippedProbeEntry> {
        self.log.snapshot()
    }
}

#[derive(Debug)]
struct HeaderSearchSkippedLookup {
    fs: LoggingSkippedFs,
    list: SearchList,
}

impl HeaderSearchSkippedLookup {
    fn record_dropped_at(&self, position: usize, angled: bool) {
        for d in self.list.dropped_probes() {
            if d.position == position && !(angled && d.group == DirGroup::Quoted) {
                self.fs.record_dropped_dir(&d.path, d.origin, d.reason.clone());
            }
        }
    }

    fn resolve_skipped_inner(
        &self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        includer_search_name: Option<&str>,
        read_platform_system: bool,
    ) -> SkippedLookupResult {
        if name.starts_with('/') {
            return match self.fs.probe_file(sm, name, true) {
                SkippedFsProbe::Found { key, sm_file, text: Some(text), .. } => {
                    SkippedLookupResult::Found(ResolvedSkippedHeader {
                        key,
                        sm_file,
                        search_name: name.to_owned(),
                        text,
                    })
                }
                SkippedFsProbe::Found { text: None, .. } | SkippedFsProbe::Opaque { .. } => {
                    SkippedLookupResult::Opaque
                }
                SkippedFsProbe::Missing { .. } => SkippedLookupResult::NotFound,
            };
        }
        if !angled {
            let dir = includer_search_name.map_or(".", parent_dir);
            let path = join_path(dir, name);
            match self.fs.probe_file(sm, &path, true) {
                SkippedFsProbe::Found { key, sm_file, text: Some(text), .. } => {
                    return SkippedLookupResult::Found(ResolvedSkippedHeader {
                        key,
                        sm_file,
                        search_name: path,
                        text,
                    });
                }
                SkippedFsProbe::Found { text: None, .. } | SkippedFsProbe::Opaque { .. } => {
                    return SkippedLookupResult::Opaque;
                }
                SkippedFsProbe::Missing { .. } => {}
            }
        }
        let dirs = self.list.dirs();
        let start = if angled { self.list.angled_start() } else { 0 };
        for (idx, dir) in dirs.iter().enumerate().skip(start) {
            self.record_dropped_at(idx, angled);
            let is_platform_angle = !read_platform_system
                && angled
                && (dir.characteristic.is_system() || dir.origin.is_toolchain());
            let path = join_path(&dir.path, name);
            match self.fs.probe_file(sm, &path, !is_platform_angle) {
                SkippedFsProbe::Found { sm_file, .. } if is_platform_angle => {
                    return SkippedLookupResult::PlatformSystem { sm_file };
                }
                SkippedFsProbe::Found { key, sm_file, text: Some(text), .. } => {
                    return SkippedLookupResult::Found(ResolvedSkippedHeader {
                        key,
                        sm_file,
                        search_name: path,
                        text,
                    });
                }
                SkippedFsProbe::Found { text: None, .. } | SkippedFsProbe::Opaque { .. } => {
                    return SkippedLookupResult::Opaque;
                }
                SkippedFsProbe::Missing { .. } => {}
            }
        }
        self.record_dropped_at(dirs.len(), angled);
        SkippedLookupResult::NotFound
    }
}

impl SkippedIncludeLookup for HeaderSearchSkippedLookup {
    fn resolve_skipped(
        &self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        includer_search_name: Option<&str>,
    ) -> SkippedLookupResult {
        self.resolve_skipped_inner(sm, name, angled, includer_search_name, false)
    }

    fn resolve_skipped_readable(
        &self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        includer_search_name: Option<&str>,
    ) -> SkippedLookupResult {
        self.resolve_skipped_inner(sm, name, angled, includer_search_name, true)
    }

    fn resolve_skipped_path(&self, sm: &SourceManager, path: &str) -> SkippedLookupResult {
        match self.fs.probe_file(sm, path, true) {
            SkippedFsProbe::Found { key, sm_file, text: Some(text), .. } => {
                SkippedLookupResult::Found(ResolvedSkippedHeader {
                    key,
                    sm_file,
                    search_name: path.to_owned(),
                    text,
                })
            }
            SkippedFsProbe::Found { text: None, .. } | SkippedFsProbe::Opaque { .. } => {
                SkippedLookupResult::Opaque
            }
            SkippedFsProbe::Missing { .. } => SkippedLookupResult::NotFound,
        }
    }

    fn skipped_probes(&self) -> Option<Vec<SkippedProbeEntry>> {
        Some(self.fs.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::include::{SkippedOpaqueReason, SkippedProbeOrigin, SkippedTargetKey};
    use crate::search::{DirGroup, MemoryFs, SearchDirSpec};

    #[derive(Debug)]
    struct CustomFs;

    impl HeaderFs for CustomFs {
        fn dir_identity(&mut self, path: &str) -> Option<String> {
            Some(path.to_owned())
        }
        fn open(&mut self, _sm: &SourceManager, _path: &str) -> Option<FileId> {
            None
        }
        fn read(&mut self, _path: &str) -> Option<Arc<[u8]>> {
            None
        }
        fn skipped_fs(&self) -> Option<Arc<dyn SkippedHeaderFs>> {
            Some(Arc::new(CustomSkippedFs))
        }
    }

    #[derive(Debug)]
    struct CustomSkippedFs;

    impl SkippedHeaderFs for CustomSkippedFs {
        fn probe_file(&self, _sm: &SourceManager, path: &str, need_text: bool) -> SkippedFsProbe {
            if path.ends_with("opaque.h") {
                return SkippedFsProbe::Opaque {
                    origin: SkippedProbeOrigin::InMemory,
                    reason: SkippedOpaqueReason::InvalidUtf8,
                };
            }
            if path.ends_with("hit.h") {
                return SkippedFsProbe::Found {
                    key: SkippedTargetKey::Memory(0, path.to_owned()),
                    sm_file: None,
                    text: need_text.then(|| Arc::from("int ok;\n")),
                    origin: SkippedProbeOrigin::InMemory,
                    identity: format!("memory:{path}"),
                };
            }
            SkippedFsProbe::Missing { origin: SkippedProbeOrigin::InMemory }
        }
    }

    #[test]
    fn header_search_skipped_lookup_logs_probes_and_dropped_dirs() {
        let sm = SourceManager::new();
        let mut fs = MemoryFs::new()
            .with_file("inc/a.h", "int a;\n")
            .with_file("sys/s.h", "int s;\n")
            .with_file("not_a_dir", "plain\n");
        let list = SearchList::build(
            &[
                SearchDirSpec::new("missing_early", DirGroup::Angled),
                SearchDirSpec::new("not_a_dir", DirGroup::Angled),
                SearchDirSpec::new("inc", DirGroup::Angled),
                SearchDirSpec::new("inc/", DirGroup::Angled),
                SearchDirSpec::new("sys", DirGroup::System),
                SearchDirSpec::new("missing_after", DirGroup::After),
            ],
            true,
            &mut fs,
        );
        let search = HeaderSearch::new(fs, list);
        let lookup = search.skipped_include_lookup().expect("lookup");
        assert_eq!(lookup.skipped_probes(), Some(Vec::new()));

        let expected = |text_read: bool| {
            vec![
                SkippedProbeEntry {
                    path: "inc/".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::DroppedSearchDir(
                        SkippedDroppedDirReason::Duplicate {
                            kept: "inc".to_owned(),
                            canonical: "memory:inc".to_owned(),
                        },
                    ),
                },
                SkippedProbeEntry {
                    path: "inc/s.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Missing,
                },
                SkippedProbeEntry {
                    path: "missing_early".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::DroppedSearchDir(
                        SkippedDroppedDirReason::Nonexistent,
                    ),
                },
                SkippedProbeEntry {
                    path: "not_a_dir".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::DroppedSearchDir(
                        SkippedDroppedDirReason::NotADirectory,
                    ),
                },
                SkippedProbeEntry {
                    path: "sys/s.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Found {
                        text_read,
                        identity: "memory:sys/s.h".to_owned(),
                    },
                },
            ]
        };

        // Angled platform system header -> text_read: false; dropped dirs passed
        // along the way are recorded, and `missing_after` after the hit is NOT.
        assert!(matches!(
            lookup.resolve_skipped(&sm, "s.h", true, None),
            SkippedLookupResult::PlatformSystem { .. }
        ));
        assert_eq!(lookup.skipped_probes(), Some(expected(false)));

        // resolve_skipped_path keeps exact path spelling and upgrades text_read.
        assert!(matches!(
            lookup.resolve_skipped_path(&sm, "sys/s.h"),
            SkippedLookupResult::Found(_)
        ));
        assert_eq!(lookup.skipped_probes(), Some(expected(true)));
    }

    #[test]
    fn header_search_skipped_lookup_wraps_custom_fs_in_logging_seam() {
        let sm = SourceManager::new();
        let mut custom = CustomFs;
        let clist =
            SearchList::build(&[SearchDirSpec::new("d", DirGroup::Angled)], true, &mut custom);
        let csearch = HeaderSearch::new(custom, clist);
        let clookup = csearch.skipped_include_lookup().expect("custom lookup");
        assert!(matches!(
            clookup.resolve_skipped(&sm, "opaque.h", true, None),
            SkippedLookupResult::Opaque
        ));
        assert!(matches!(
            clookup.resolve_skipped(&sm, "hit.h", true, None),
            SkippedLookupResult::Found(_)
        ));
        assert_eq!(
            clookup.skipped_probes(),
            Some(vec![
                SkippedProbeEntry {
                    path: "d/hit.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: true,
                        identity: "memory:d/hit.h".to_owned(),
                    },
                },
                SkippedProbeEntry {
                    path: "d/opaque.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Opaque(SkippedOpaqueReason::InvalidUtf8),
                },
            ])
        );
    }
}
