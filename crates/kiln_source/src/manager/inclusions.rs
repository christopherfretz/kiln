//! The `#include` directives a location was entered through, and where
//! that chain ends (spec/source.md "Inclusion chains").
//!
//! A file range remembers the header name of the `#include` that entered
//! it ([`SourceManager::include_loc`]). Whether a chain that stops has
//! reached the main file is not in the ranges: every buffer has a range
//! of its own without an includer. So the preprocessor tells the manager,
//! for this run only (nothing here is in a snapshot), which buffer is the
//! main file, which one holds the command line's `-include`s, and where
//! the `#` of each directive is.

use std::sync::PoisonError;

use super::{FileRange, SourceManager};
use crate::fx::FxHashSet;
use crate::loc::{FileId, Loc};

/// What the preprocessor told the manager about this run's unit.
#[derive(Debug, Default)]
pub(super) struct UnitEntry {
    /// The main file, once it was entered.
    main: Option<FileId>,
    /// The buffers holding the command line's `-include`s and `-imacros`.
    command_line: Vec<FileId>,
    /// The main header of the precompiled header this run restored, and its
    /// name as an `-include` of it has it.
    precompiled: Option<(FileId, Box<str>)>,
    /// Buffers entered in their own range by something that is not the
    /// command line: a chain that stops there says nothing.
    own_range: FxHashSet<FileId>,
    /// `(start of an inclusion range, the directive's `#`)`, by start.
    directives: Vec<(u32, Loc)>,
}

/// Where a chain of `#include` directives ends
/// ([`SourceManager::inclusion_chain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InclusionRoot {
    /// In the main file of the run.
    MainFile,
    /// At an `-include` or `-imacros` of the command line: the location of
    /// its header name in the buffer that holds the command line.
    CommandLine(Loc),
    /// At the main header of the precompiled header the command line names
    /// ([`SourceManager::precompiled_header_name`]), which a run without
    /// the snapshot enters like an `-include`.
    PrecompiledHeader,
    /// Unknown: the chain may go on.
    Unknown,
}

impl SourceManager {
    /// Says that `file` is the main file, entered in its own range.
    pub fn set_main_file(&self, file: FileId) {
        self.unit_entry.write().unwrap_or_else(PoisonError::into_inner).main = Some(file);
    }

    /// Says that `file` is a predefines buffer whose `#include` lines are
    /// this run's `-include`s and `-imacros`.
    pub fn add_command_line_buffer(&self, file: FileId) {
        self.unit_entry.write().unwrap_or_else(PoisonError::into_inner).command_line.push(file);
    }

    /// Says that `file` is the main header of the precompiled header whose
    /// snapshot this run restored. `name` is what the run would give to
    /// `-include` if it read the header as text instead.
    pub fn set_precompiled_header(&self, file: FileId, name: &str) {
        self.unit_entry.write().unwrap_or_else(PoisonError::into_inner).precompiled =
            Some((file, name.into()));
    }

    /// The name given to [`Self::set_precompiled_header`].
    pub fn precompiled_header_name(&self) -> Option<String> {
        let u = self.unit_entry.read().unwrap_or_else(PoisonError::into_inner);
        u.precompiled.as_ref().map(|(_, name)| name.to_string())
    }

    /// Says that a directive or an import entered `file` in the buffer's
    /// own range (location space is used up, or a module unit): its
    /// locations do not say how they were reached.
    pub fn note_own_range_entry(&self, file: FileId) {
        self.unit_entry.write().unwrap_or_else(PoisonError::into_inner).own_range.insert(file);
    }

    /// Records the `#` of the directive that entered the inclusion range
    /// starting at `base` ([`Self::add_inclusion`]).
    pub fn set_inclusion_directive(&self, base: Loc, hash: Loc) {
        if !base.is_file() || !hash.is_file() {
            return;
        }
        let mut u = self.unit_entry.write().unwrap_or_else(PoisonError::into_inner);
        let at = u.directives.partition_point(|&(b, _)| b < base.0);
        match u.directives.get_mut(at) {
            Some(d) if d.0 == base.0 => d.1 = hash,
            _ => u.directives.insert(at, (base.0, hash)),
        }
    }

    /// The `#`s of the `#include` directives through which the file
    /// holding `loc` was entered, innermost first, and where the chain
    /// ends. A macro location counts as its
    /// [`expansion_loc`](Self::expansion_loc).
    ///
    /// The main file has no directive and ends in [`InclusionRoot::MainFile`].
    /// An `-include` is not a directive in a file: it is the end of the
    /// chain, not an entry. Everything the manager cannot vouch for (a
    /// virtual or predefined buffer, a file of a module file, a file entered
    /// without an inclusion range) ends in
    /// [`InclusionRoot::Unknown`], with the directives known up to there.
    /// Presumed locations (`#line`) play no part.
    pub fn inclusion_chain(&self, loc: Loc) -> (Vec<Loc>, InclusionRoot) {
        let mut out = Vec::new();
        let mut at = self.expansion_loc(loc);
        loop {
            let Some((r, _)) = self.find_range(at) else { return (out, InclusionRoot::Unknown) };
            let name = r.included_from;
            if !name.is_valid() {
                return (out, self.chain_root(&r));
            }
            // Every link points to an earlier range, so the walk ends.
            let includer = self.find_range(name).filter(|_| name.0 < r.start);
            let Some((up, _)) = includer else { return (out, InclusionRoot::Unknown) };
            let predefined = {
                let u = self.unit_entry.read().unwrap_or_else(PoisonError::into_inner);
                if u.command_line.contains(&up.file) {
                    return (out, InclusionRoot::CommandLine(name));
                }
                u.main != Some(up.file)
                    && self.is_virtual(up.file)
                    && self.file_name(up.file).starts_with('<')
            };
            // Another unit's predefines: a module file's command line.
            if predefined {
                return (out, InclusionRoot::Unknown);
            }
            let Some(hash) = self.directive_of(&r) else { return (out, InclusionRoot::Unknown) };
            out.push(hash);
            at = name;
        }
    }

    /// Where a chain that stops in `r`, a range without an includer, ends.
    fn chain_root(&self, r: &FileRange) -> InclusionRoot {
        let start = Loc(r.start);
        let u = self.unit_entry.read().unwrap_or_else(PoisonError::into_inner);
        if r.start != self.file(r.file).start() || u.own_range.contains(&r.file) {
            return InclusionRoot::Unknown;
        }
        if u.main == Some(r.file) {
            let entered_here = !self.is_snapshot_prefix_loc(start) && !self.is_partial_entry(start);
            return if entered_here { InclusionRoot::MainFile } else { InclusionRoot::Unknown };
        }
        match &u.precompiled {
            Some((file, _)) if *file == r.file => InclusionRoot::PrecompiledHeader,
            _ => InclusionRoot::Unknown,
        }
    }

    /// The `#` of the directive that entered the inclusion range `r`: the
    /// recorded one, else (a range restored from a precompiled header or a
    /// module file) read back from the text before the header name. That
    /// reads the includer from disk when nothing did before; one that is
    /// gone or changed has no directive, and nothing is reported.
    ///
    /// The comparison is with the disk, not with an [`Overlay`](crate::Overlay):
    /// the front-end library entry refuses an overlay on a module file's
    /// input, and `-include-pch`. Whoever lifts one of these refusals must
    /// make this look at the overlay first.
    fn directive_of(&self, r: &FileRange) -> Option<Loc> {
        {
            let u = self.unit_entry.read().unwrap_or_else(PoisonError::into_inner);
            if let Ok(i) = u.directives.binary_search_by_key(&r.start, |&(b, _)| b) {
                return Some(u.directives[i].1);
            }
        }
        let (up, name) = self.find_range(r.included_from)?;
        let text = self.file(up.file).text_on_disk(self.work_dir())?;
        let hash = directive_before(text, name as usize)?;
        Some(Loc(up.start + u32::try_from(hash).ok()?))
    }
}

/// The offset of the `#` of the `#include` whose header name (or the macro
/// that expands to it) is at `name` in `text`, when the text says so
/// without doubt; the caller knows that `name` is a directive's.
///
/// It reads one physical line: blanks and whole comments, the `#`, the
/// directive's name, blanks. Anything else (a line splice, a comment or a
/// token after the `#`, a digraph) is `None`: such a line can also be the
/// rest of a comment that an earlier line opened, or of a spliced one.
fn directive_before(text: &str, name: usize) -> Option<usize> {
    let head = text.get(..name)?;
    let line = head.rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let before = head[..line].trim_end_matches([' ', '\t', '\x0b', '\x0c', '\n', '\r']);
    if before.ends_with('\\') || before.ends_with("??/") {
        return None;
    }
    let blank = [' ', '\t', '\x0b', '\x0c'];
    let mut rest = head[line..].trim_start_matches(blank);
    while let Some(c) = rest.strip_prefix("/*") {
        rest = c.split_once("*/")?.1.trim_start_matches(blank);
    }
    let hash = name - rest.len();
    let word = rest.strip_prefix('#')?.trim_matches(blank);
    matches!(word, "include" | "include_next" | "import").then_some(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line whose `#` is certain is read, any other is refused.
    #[test]
    fn a_directive_is_read_back_only_when_its_line_says_so() {
        let at = |text: &str| {
            let name = text.rfind('"').and_then(|e| text[..e].rfind('"')).unwrap();
            directive_before(text, name)
        };
        assert_eq!(at("#include \"a.h\"\n"), Some(0));
        assert_eq!(at("int x;\n  #  include_next\t\"a.h\""), Some(9));
        assert_eq!(at("int x;\r#import \"a.h\""), Some(7));
        assert_eq!(at("/* c */ /* d */ #include\"a.h\""), Some(16));
        for text in [
            "\\\n#include \"a.h\"",
            "#include \\\n\"a.h\"",
            "#include /*\n#include /* c */ \"a.h\"",
            "#include /*\n*/ \"a.h\"",
            "# /**/ include \"a.h\"",
            "%:include \"a.h\"",
            "#include EMPTY \"a.h\"",
            "/*\n#include */ #include \"a.h\"",
            "??/\n#include \"a.h\"",
        ] {
            assert_eq!(at(text), None, "{text:?}");
        }
    }
}
