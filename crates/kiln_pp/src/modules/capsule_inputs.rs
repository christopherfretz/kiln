//! Evidence that header-unit replay gives carried constants the same inputs.

use std::hash::Hash;
use std::path::Path;

use kiln_source::fx::FxHashSet;
use kiln_source::{FileId, SourceManager, Span};

use super::{Ctx, ModState, Replay};
use crate::bmi::{Capsule, CapsuleFile, INCLUDER_NONE, IncludeHit, IncludeKey};
use crate::include::{IncludeRequest, ResolvedInclude};
use crate::preprocessor::Preprocessor;

/// Binds each original buffer to exactly one current buffer, covering
/// aliases in include guards and `#pragma once` as well as the text.
struct Files<T> {
    mapped: Vec<Option<T>>,
    reverse: FxHashSet<T>,
}

impl<T: Copy + Eq + Hash> Files<T> {
    fn new(n: usize, main: T) -> Self {
        let mut mapped = vec![None; n];
        mapped[0] = Some(main);
        Self { mapped, reverse: FxHashSet::from_iter([main]) }
    }

    fn get(&self, index: u32) -> Option<T> {
        self.mapped.get(index as usize).copied().flatten()
    }

    fn matches(&mut self, index: u32, incoming: T, same_file: impl FnOnce() -> bool) -> bool {
        let Some(entry) = self.mapped.get_mut(index as usize) else { return false };
        if let Some(mapped) = *entry {
            return incoming == mapped;
        }
        if !same_file() || !self.reverse.insert(incoming) {
            return false;
        }
        *entry = Some(incoming);
        true
    }

    fn complete(&self) -> bool {
        self.reverse.len() == self.mapped.len()
    }
}

fn live_file_matches(sm: &SourceManager, old: &CapsuleFile, new: FileId) -> bool {
    !old.disk_path.is_empty()
        && sm.disk_path(new).as_deref() == Some(Path::new(&old.disk_path))
        && sm.text(new) == old.text
        && sm.file_matches_disk(new)
}

fn same_resolution(
    old: &IncludeHit,
    lookup: Option<u32>,
    system: bool,
    extern_c: bool,
    path: Option<&str>,
) -> bool {
    (old.lookup_index, old.system, old.extern_c, old.path.as_deref())
        == (lookup, system, extern_c, path)
}

pub(crate) fn live_includes_match(
    sm: &SourceManager,
    capsule: &Capsule,
    main: FileId,
    mut lookup: impl FnMut(&IncludeRequest) -> Option<ResolvedInclude>,
) -> bool {
    if capsule.files.is_empty() {
        return false;
    }
    let mut files = Files::new(capsule.files.len(), main);
    for entry in &capsule.includes {
        let key = &entry.key;
        let includer = if key.includer == INCLUDER_NONE {
            None
        } else {
            let Some(file) = files.get(key.includer) else { return false };
            Some(file)
        };
        let req = IncludeRequest {
            kind: key.kind,
            name: key.name.clone(),
            angled: key.angled,
            includer,
            lookup_from: key.lookup_from,
            name_span: Span::INVALID,
            directive_span: Span::INVALID,
        };
        match (&entry.hit, lookup(&req)) {
            (None, None) => {}
            (Some(old), Some(new))
                if same_resolution(
                    old,
                    new.lookup_index,
                    new.system,
                    new.extern_c,
                    new.path.as_deref(),
                ) && files.matches(old.file, new.file, || {
                    live_file_matches(sm, &capsule.files[old.file as usize], new.file)
                }) => {}
            _ => return false,
        }
    }
    files.complete()
}

fn replayed_includes_match(
    sm: &SourceManager,
    capsule: &Capsule,
    main: FileId,
    r: &Replay,
) -> bool {
    let Some(&root) = r.index.get(&main) else { return false };
    let mut files = Files::new(capsule.files.len(), root);
    for entry in &capsule.includes {
        let mut key: IncludeKey = entry.key.clone();
        if key.includer != INCLUDER_NONE {
            let Some(index) = files.get(key.includer) else { return false };
            key.includer = index;
        }
        match (&entry.hit, r.includes.get(&key)) {
            (None, Some(None)) => {}
            (Some(old), Some(Some(new)))
                if same_resolution(
                    old,
                    new.lookup_index,
                    new.system,
                    new.extern_c,
                    new.path.as_deref(),
                ) && files.matches(old.file, new.file, || {
                    let idx = new.file as usize;
                    let expected = &capsule.files[old.file as usize];
                    let (path, disk_path, text) = &r.files[idx];
                    let text = r.ids[idx].map_or(text.as_deref(), |id| Some(sm.text(id)));
                    expected.path == *path
                        && expected.disk_path == *disk_path
                        && text == Some(expected.text.as_str())
                }) => {}
            _ => return false,
        }
    }
    files.complete()
}

impl Preprocessor<'_, '_> {
    pub(super) fn header_input_digest(&self) -> Option<u64> {
        // Conservatively require the target's ordinary FP evaluation method.
        if self.features.flt_eval_method() != 0 {
            return None;
        }
        let features = self.features.header_input_digest()?;
        let conditions = match self.evaluator.as_deref() {
            Some(evaluator) => Some(evaluator.header_input_digest()?),
            None => None,
        };
        let options = (
            self.opts.lex_options(),
            self.opts.keep_macro_comments,
            self.opts.max_include_depth,
            self.opts.parser_pragmas,
            self.opts.char8,
            self.opts.suppress_include_not_found,
            self.sm.source_path_style(),
        );
        let inputs = (features, conditions, options);
        Some(kiln_source::hash::content_hash(format!("header inputs {inputs:?}").as_bytes()))
    }

    pub(super) fn header_carry_inputs_match(
        &mut self,
        c: &Capsule,
        unit: &str,
        main: FileId,
        ctx: Ctx,
    ) -> bool {
        // Import records have paths but no content witnesses, and embed
        // records have bytes but no source identities. Neither proves reuse.
        if c.header_input_digest.is_none()
            || !c.imports.is_empty()
            || !c.embeds.is_empty()
            || c.header_input_digest != self.header_input_digest()
        {
            return false;
        }
        let Some(m) = &self.modules else { return false };
        let replay = match ctx {
            Ctx::Replay(i) => m.replays.get(i),
            _ => None,
        };
        let builtin = replay.map_or(m.builtin_file, |r| r.builtin);
        if c.predefines != builtin.map_or("", |id| self.sm.text(id))
            || overlapping_header_unit(self.sm, c, unit, m)
        {
            return false;
        }
        if c.includes.is_empty() {
            return true;
        }
        if !live_file_matches(self.sm, &c.files[0], main) {
            return false;
        }
        if let Some(r) = replay {
            replayed_includes_match(self.sm, c, main, r)
        } else {
            self.resolver.capsule_includes_match(self.sm, c, main)
        }
    }
}

/// A source-built nested unit can now be reused or supplied as a module
/// file. Only another unit named by this capsule's files or lookups can
/// change its inputs this way.
fn overlapping_header_unit(
    sm: &SourceManager,
    capsule: &Capsule,
    unit: &str,
    m: &ModState,
) -> bool {
    let work_dir = sm.work_dir();
    let canonical = |path: &Path| {
        work_dir.canonicalize(path).unwrap_or_else(|_| work_dir.join(path).into_owned())
    };
    let mapped = m
        .opts
        .module_files
        .iter()
        .map(|(name, _)| name.as_str())
        .chain(m.replays.iter().flat_map(|r| r.imports.iter().map(|(name, _)| name.as_str())))
        .filter(|&name| name != unit)
        .filter_map(|name| name.strip_prefix('"'))
        .map(|path| canonical(Path::new(path)));
    let built = m
        .built
        .keys()
        .filter_map(|name| m.header_files.get(name))
        .filter_map(|&(file, _)| {
            sm.disk_path(file).or_else(|| {
                // A recorded copy has no live disk path. The producer's
                // path still identifies the unit for the overlap check.
                m.replays.iter().find_map(|replay| {
                    let &index = replay.index.get(&file)?;
                    let (_, path, _) = &replay.files[index as usize];
                    (!path.is_empty()).then(|| Path::new(path).to_path_buf())
                })
            })
        })
        .map(|path| canonical(&path));
    let known: FxHashSet<_> = mapped.chain(built).collect();
    if known.is_empty() {
        return false;
    }
    // Include queries can repeat a file's disk path. Check each spelling
    // once while keeping distinct spellings that might resolve to it.
    let mut checked = FxHashSet::default();
    capsule
        .files
        .iter()
        .map(|f| f.disk_path.as_str())
        .chain(capsule.includes.iter().filter_map(|e| e.hit.as_ref()?.path.as_deref()))
        .filter(|&path| !path.is_empty() && checked.insert(path))
        .any(|path| known.contains(&canonical(Path::new(path))))
}
