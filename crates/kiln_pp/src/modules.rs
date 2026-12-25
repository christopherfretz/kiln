//! Module and import directives with modules enabled (spec/modules.md §3):
//! the directive is consumed here and reported as a [`ModuleDirective`];
//! an import builds the imported unit in-process by pushing its source
//! with fresh preprocessor state, bracketed by [`Marker::UnitBegin`] /
//! [`Marker::UnitEnd`].

use kiln_source::fx::{FxHashMap, FxHashSet};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kiln_diag::{Diag, DiagId};
use kiln_lex::{Punct, TokKind, Token};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, Span};

use crate::bmi::{
    self, BmiError, Capsule, CapsuleFile, EmbedEntry, EmbedKey, IncludeEntry, IncludeHit,
    IncludeKey, UnitKind,
};
use crate::callbacks::ModuleFileRead;
use crate::directive::Dir;
use crate::include::{EmbedData, EmbedRequest, IncludeKind, IncludeRequest, ResolvedInclude};
use crate::macros::{MacroDef, MacroTable, SymMap};
use crate::preprocessor::{Frame, Marker, Preprocessor, ReplayLookup};

pub(crate) mod capsule_inputs;
mod header_unit;

/// Where module interfaces are found (spec/modules.md §2, §11).
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent command-line switches")]
pub struct ModuleOptions {
    /// `-fmodule-file=<name>=<path>`: the source or module file of module
    /// `<name>` (`M:P` for a partition).
    pub module_files: Vec<(String, PathBuf)>,
    /// Interface sources already in the source manager (WP-2824,
    /// spec/modules.md §2 item 0): module `<name>` (`M:P` for a
    /// partition) is built from buffer `FileId` (typically one
    /// [`SourceManager::add_virtual`](kiln_source::SourceManager::add_virtual)
    /// made), as a source named by [`module_files`](Self::module_files)
    /// would be. Looked up before every other step; the last entry of a
    /// name wins. A buffer is always a source, never read as a module
    /// file, and nothing of the host's file system is asked for it. For
    /// embedders (tooling clients); the driver never sets it.
    pub module_buffers: Vec<(String, FileId)>,
    /// `-fprebuilt-module-path=<dir>`, in order: `<dir>/<name>.pcm`, then
    /// `.cppm`, `.ixx`, `.cpp` (`M-P.*` for partition `M:P`).
    pub prebuilt_paths: Vec<PathBuf>,
    /// This compilation's flags fingerprint, compared with a module
    /// file's (spec/modules.md §11.4).
    pub fingerprint: Vec<(String, String)>,
    /// Record the main unit's inputs for a module file
    /// ([`Preprocessor::take_capsule`]).
    pub record: bool,
    /// The libc++ module source directory (`<llvm>/share/libc++/v1`),
    /// holding `std.cppm` and `std.compat.cppm`.
    pub std_dir: Option<PathBuf>,
    /// Dependency scanning (`kiln-scan-deps`, spec/modules.md §11.9):
    /// module directives are recorded ([`Preprocessor::scanned_imports`])
    /// and no named module is imported; a header unit is built from its
    /// source, so its macros and files reach the scan (§11.9).
    pub scan: bool,
    /// Preprocessing only (`-E`, `-M`, spec/modules.md §2): module and
    /// named-module import directives stay text; a header-unit import is
    /// performed for its macros, its tokens are not part of the output,
    /// and the directive is printed as written.
    pub text: bool,
    /// The main unit is a header unit (`-fmodule-header`, spec/modules.md
    /// §11.6): its key, `"` plus the header's canonical path. Its module
    /// file is of kind [`UnitKind::HeaderUnit`], and a module declaration
    /// in it is an error.
    pub header_unit: Option<String>,
    /// The hidden `-fkiln-bmi-image`: build an imported unit from its
    /// module file's declaration image when it has one and the name gate
    /// passes (spec/modules.md §11.11 "Part 2a"); otherwise replay.
    pub image: bool,
    /// The identity of the kiln build this is, from the program's top
    /// (`kiln_driver::version::build_id`; spec/driver.md "Build
    /// identity"): written into a module file and compared when one is
    /// read ([`bmi::same_build`]).
    ///
    /// The driver sets it to `kiln_driver::version::build_id()`; a program
    /// that uses this crate or `kiln_parse` without the driver sets it
    /// itself, to a text that changes whenever the kiln it links does.
    /// Left empty (the default), every module file is refused with an
    /// error that names this field. Data the program reads when it runs is
    /// not in it: [`bmi::FINGERPRINT_PREDEFINES`] names the one that
    /// decides what a module file says.
    pub build: String,
    /// The consumer's declaration image format, when supplied by sema.
    pub image_version: Option<u32>,
    /// The toolchain's module-file cache for libc++'s `std` and
    /// `std.compat` (spec/modules.md §11.12): asked wherever one of them
    /// would otherwise be built from its source in `std_dir`.
    pub std_cache: Option<StdModuleCache>,
    /// A header unit's exported macros are made visible as they are,
    /// not through a write and read of the preprocessor-state record
    /// (spec/modules.md §11.13 "Header units"). Off by default.
    pub no_unit_record: bool,
}

/// The toolchain's module-file cache for `std` and `std.compat`
/// (spec/modules.md §11.12).
#[derive(Clone)]
pub struct StdModuleCache(pub Rc<dyn StdModuleLookup>);

/// What a [`StdModuleCache`] does. `name` is `std` or `std.compat`,
/// `source` its libc++ source.
pub trait StdModuleLookup {
    /// The module file to read instead of `source` (built and stored on a
    /// miss), or `None` to build the unit from its source in-process
    /// (part A).
    fn find(&self, name: &str, source: &Path) -> Option<StdModuleFile>;

    /// The file [`Self::find`] or [`Self::refused`] gave last for `name`
    /// is the one imported.
    fn used(&self, name: &str);

    /// That file could not be read, because of `why`, and is not used: the
    /// file to read in its place (the entry built again), or `None` to
    /// build the unit from its source.
    fn refused(&self, name: &str, source: &Path, why: &str) -> Option<StdModuleFile>;
}

/// A module file the [`StdModuleCache`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StdModuleFile {
    /// The module file (absolute).
    pub path: PathBuf,
    /// The files its build read, its libc++ source first: the cache
    /// entry's stamp, so the same on a hit and on a miss (spec/driver.md
    /// "Dependency output").
    pub inputs: Vec<String>,
}

/// Where [`Preprocessor::find_module`] found a module.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Found {
    /// `-fmodule-file=<name>=<path>`.
    ModuleFile,
    /// A `-fprebuilt-module-path` directory.
    Prebuilt,
    /// The path a module file read so far recorded for its import.
    Recorded,
    /// libc++'s module directory (`std`, `std.compat`).
    StdDir,
}

impl std::fmt::Debug for StdModuleCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StdModuleCache")
    }
}

/// A consumed module or import directive ([cpp.module], [cpp.import]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleDirective {
    /// The first token (`export`, `module` or `import`).
    pub span: Span,
    /// Starts with `export`.
    pub export: bool,
    /// The `module` / `import` keyword (`span` unless `export`).
    pub kw: Span,
    /// What it declares.
    pub kind: DirectiveKind,
    /// The `#` of the unit's first directive, when a directive other than
    /// a null directive, a line marker, `#line`, `#pragma`, `#error`,
    /// `#warning` or `#ident` preceded this one in the unit's own file
    /// ([cpp.pre]/1 as amended by P3868R1; clang 22's first pp-token).
    pub after_directive: Option<Loc>,
    /// The offset just past the newline ending the directive, for one of
    /// the main unit's own main file outside any `#include` and macro
    /// expansion (the preamble of a declaration image, spec/modules.md
    /// §11.11 "Imports, partitions and using-declarations"); `None`
    /// otherwise.
    pub end: Option<u32>,
    /// The token ranges of its parts, for the declaration-extent table
    /// (spec/ast.md §19.9).
    pub parts: DirectiveParts,
}

/// The parts of a [`ModuleDirective`] as written: each a range from its
/// first token's start to its last token's end, [`Span::INVALID`] when
/// absent (spec/ast.md §19.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DirectiveParts {
    /// The module-name (every dotted component) or the header-name;
    /// invalid for `import :P;`.
    pub name: Span,
    /// The module-partition, from its `:` to its last component.
    pub partition: Span,
    /// What lies between the name and the `;`: the
    /// attribute-specifier-seq.
    pub attrs: Span,
    /// The `;`; invalid when it is missing.
    pub semi: Span,
}

/// The kinds of [`ModuleDirective`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectiveKind {
    /// `module;`: starts the global module fragment.
    GlobalFragment,
    /// `module M.N;` / `module M:P;` (with `export`: an interface).
    Module {
        /// The module name, dotted (`M.N`).
        name: String,
        /// The partition name, if any (`P`).
        partition: Option<String>,
        /// The name's first token.
        name_span: Span,
    },
    /// `module :private;`.
    Private {
        /// The `private` token.
        span: Span,
    },
    /// `import M;`, `import :P;`, `import M:P;`, `import <h>;`.
    Import {
        /// The unit's key: the module name (`M`, `M:P`), the partition
        /// as written (`:P`) outside a named module, or `"` plus the
        /// path of a header unit.
        key: String,
        /// As written (for diagnostics).
        display: String,
        /// A header unit.
        header: bool,
        /// The name's first token.
        name_span: Span,
    },
    /// A malformed directive (already diagnosed).
    Invalid,
}

/// An imported unit whose image takes over after its preamble (S6,
/// spec/modules.md §11.11 "Imports, partitions and using-declarations"):
/// what [`Preprocessor::image_stop_reached`] needs at the preamble's end.
pub(crate) struct ImageStop {
    key: String,
    path: String,
    bytes: Vec<u8>,
    preamble: u32,
    gated: Vec<String>,
    span: Span,
}

/// How an imported module file that holds a declaration image was read,
/// with the image enabled (spec/modules.md §11.11 "Part 2a"): the
/// driver's `-v` notes ([`Preprocessor::image_imports`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageImport {
    /// The unit's key (`M`, `M:P`).
    pub key: String,
    /// `None` when the unit was built from its image; else why it was
    /// replayed.
    pub replayed: Option<String>,
}

/// The importer's preprocessor state, saved while an imported unit is
/// read (a unit starts with only the predefined macros).
pub(crate) struct UnitSave {
    key: String,
    header: bool,
    macros: MacroTable,
    once_files: FxHashSet<FileId>,
    import_entered: FxHashSet<FileId>,
    guards: FxHashMap<FileId, Symbol>,
    poisoned: SymMap<Span>,
    pushed: SymMap<Vec<Option<Arc<MacroDef>>>>,
    if_ndef: Option<Symbol>,
    include_depth: u32,
    first_hash: Option<Loc>,
    pre_directive: bool,
    module: Option<String>,
    /// The unit is read from a module file's record
    /// ([`PpCallbacks::module_unit`](crate::PpCallbacks::module_unit)).
    from_module_file: bool,
    import_loc: Loc,
    /// Saved active provenance scopes of the importer while the isolated unit
    /// is preprocessed (WP-5182).
    saved_scopes: crate::record::SavedScopes,
}

/// A module file (`.pcm`) loaded during preprocessing, with its byte size and
/// 128-bit FNV-1a digest computed directly from the bytes read at load time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedBmi {
    /// Resolved path of the module file.
    pub path: PathBuf,
    /// Exact byte count read by the loader.
    pub size: u64,
    /// 128-bit FNV-1a digest of the bytes read by the loader.
    pub digest: u128,
}

/// Per-invocation module state.
#[derive(Debug, Default)]
pub(crate) struct ModState {
    pub(crate) opts: ModuleOptions,
    /// Units being built, outermost first.
    pub(crate) building: Vec<String>,
    /// Units built, and the macros a header unit exports.
    built: HashMap<String, Vec<Arc<MacroDef>>>,
    /// Per-header-unit `(entered, once_files)` merged into importers on import
    /// (matching clang `HeaderSearch::ShouldEnterIncludeFile`, WP-3863).
    header_files_state: HashMap<String, (Vec<FileId>, Vec<FileId>)>,
    /// The named module of the current unit (after its module
    /// declaration).
    module: Option<String>,
    /// The predefines buffer (`<built-in>`), re-entered by every unit.
    pub(crate) builtin_file: Option<FileId>,
    /// The most recent resolution of each header-unit import.
    header_files: HashMap<String, HeaderFile>,
    /// Stable header identities and the first unit key assigned to each.
    header_keys: HashMap<FileId, String>,
    /// Inputs that must agree before a completed header unit can be shared
    /// with another resolver context.
    header_inputs: HashMap<String, HeaderInputs>,
    /// The main unit's inputs, recorded for a module file.
    pub(crate) record: Option<Box<Recorder>>,
    /// Module files being or having been replayed.
    replays: Vec<Replay>,
    /// Identical fallback buffers shared by separate replays of the same
    /// recorded path. None of these buffers is indexed as a live file.
    recorded_copies: HashMap<(String, String), Vec<FileId>>,
    /// A recorded fallback and a live buffer can stand for the same
    /// header unit even though they cannot share locations.
    recorded_disk_files: HashMap<FileId, FileId>,
    /// Parallel to `building`: the replay of each unit read from a module
    /// file.
    unit_replay: Vec<Option<usize>>,
    /// The replay of the main unit, when it is read from a module file.
    main_replay: Option<usize>,
    /// The carried constants of the main unit's module file (a `.pcm`
    /// input of kind 2), until the parser takes them.
    main_carried: Option<Rc<bmi::CarriedSection>>,
    /// The main unit's module declaration: its key and, when it is
    /// importable, its kind.
    main_unit: Option<(String, Option<UnitKind>)>,
    /// With [`ModuleOptions::scan`]: the main unit's named-module imports
    /// (`M`, `M:P`), in order, without duplicates.
    scanned: Vec<String>,
    /// The imports that met the image gate, in order.
    image_log: Vec<ImageImport>,
    /// Resolved paths of every module file (`.pcm`) successfully loaded during
    /// this run, in load order (deduplicated).
    loaded_bmi_files: Vec<PathBuf>,
    /// Load-time `(path, size, digest)` records for every module file (`.pcm`)
    /// successfully loaded during this run, computed directly from the bytes
    /// read by the loader (zero second disk read).
    loaded_bmis: Vec<LoadedBmi>,
}

impl ModState {
    pub(crate) fn new(opts: ModuleOptions) -> ModState {
        let record = opts.record.then(Box::default);
        let main_unit = opts.header_unit.clone().map(|k| (k, Some(UnitKind::HeaderUnit)));
        ModState { opts, record, main_unit, ..ModState::default() }
    }

    /// The first field that keeps a snapshot from being taken (spec/pp.md
    /// "Snapshots"): only `opts` (configuration) and `builtin_file`
    /// (state) are carried, so every other field must be as a fresh
    /// state has it: no unit read, built, imported or recorded.
    pub(crate) fn snap_unready(&self) -> Option<&'static str> {
        let ModState {
            opts: _,
            building,
            built,
            header_files_state,
            module,
            builtin_file: _,
            header_files,
            header_keys,
            header_inputs,
            record,
            replays,
            recorded_copies,
            recorded_disk_files,
            unit_replay,
            main_replay,
            main_carried,
            main_unit,
            scanned,
            image_log,
            loaded_bmi_files,
            loaded_bmis,
        } = self;
        let field = if !building.is_empty() || !unit_replay.is_empty() {
            "building: inside an imported unit"
        } else if !built.is_empty()
            || !header_files_state.is_empty()
            || !header_files.is_empty()
            || !header_keys.is_empty()
            || !header_inputs.is_empty()
            || !image_log.is_empty()
        {
            "built: a unit was imported"
        } else if module.is_some() || main_unit.is_some() {
            "module: a module declaration was read"
        } else if record.is_some() {
            "record: a module file is being recorded"
        } else if !replays.is_empty()
            || !recorded_copies.is_empty()
            || !recorded_disk_files.is_empty()
            || main_replay.is_some()
            || main_carried.is_some()
            || !loaded_bmi_files.is_empty()
            || !loaded_bmis.is_empty()
        {
            "replays: a module file was replayed"
        } else if !scanned.is_empty() {
            "scanned: an import was scanned"
        } else {
            return None;
        };
        Some(field)
    }
}

/// The resolver lookups of the main unit, for its module file
/// (spec/modules.md §11.2).
#[derive(Debug, Default)]
pub(crate) struct Recorder {
    files: Vec<FileId>,
    index: HashMap<FileId, u32>,
    includes: Vec<IncludeEntry>,
    include_keys: HashSet<IncludeKey>,
    embeds: Vec<EmbedEntry>,
    embed_keys: HashSet<EmbedKey>,
    imports: Vec<(String, String)>,
    varying_header_input: bool,
}

impl Recorder {
    pub(crate) fn file(&mut self, f: FileId) -> u32 {
        if let Some(&i) = self.index.get(&f) {
            return i;
        }
        let i = u32::try_from(self.files.len()).unwrap_or(bmi::INCLUDER_NONE - 1);
        self.files.push(f);
        self.index.insert(f, i);
        i
    }

    fn includer(&mut self, f: Option<FileId>) -> u32 {
        f.map_or(bmi::INCLUDER_NONE, |f| self.file(f))
    }
}

/// A module file read back: its lookups answered from the logs and its
/// files loaded on first use (spec/modules.md §11.2).
struct Replay {
    /// The module file's path.
    path: String,
    /// The directive that loaded it, or None for a main BMI input.
    import_span: Option<Span>,
    /// Each file's spelled path, exporter absolute disk path, and (until loaded) text.
    files: Vec<(String, String, Option<String>)>,
    ids: Vec<Option<FileId>>,
    index: HashMap<FileId, u32>,
    includes: HashMap<IncludeKey, Option<IncludeHit>>,
    embeds: HashMap<EmbedKey, Option<Vec<u8>>>,
    /// The unit's own `<built-in>` buffer.
    builtin: Option<FileId>,
    imports: Vec<(String, String)>,
}

impl std::fmt::Debug for Replay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replay").field("path", &self.path).finish_non_exhaustive()
    }
}

impl Replay {
    fn new(path: String, c: Capsule, builtin: Option<FileId>, import_span: Option<Span>) -> Replay {
        let ids = vec![None; c.files.len()];
        Replay {
            path,
            import_span,
            files: c.files.into_iter().map(|f| (f.path, f.disk_path, Some(f.text))).collect(),
            ids,
            index: HashMap::new(),
            includes: c.includes.into_iter().map(|e| (e.key, e.hit)).collect(),
            embeds: c.embeds.into_iter().map(|e| (e.key, e.bytes)).collect(),
            builtin,
            imports: c.imports,
        }
    }

    fn includer(&self, f: Option<FileId>) -> u32 {
        match f {
            None => bmi::INCLUDER_NONE,
            Some(f) => self.index.get(&f).copied().unwrap_or(bmi::INCLUDER_NONE - 1),
        }
    }
}

/// Whose lookups a resolver request belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Ctx {
    /// The main unit (or a header unit it imports): the header search,
    /// recorded when a module file is requested.
    Main,
    /// A unit read from a module file.
    Replay(usize),
    /// A named module built from its source (part A): the header search.
    Source,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HeaderContext {
    resolver: Ctx,
    /// The open ancestor header capsules, outermost first. They can supply
    /// module-file mappings but do not own the nested include lookups.
    ancestors: Vec<usize>,
}

#[derive(Debug)]
struct HeaderInputs {
    source: HeaderFile,
    context: HeaderContext,
    first_import: Span,
    builtin: Option<FileId>,
    /// The external header-unit capsule, when its primary text matched.
    capsule: Option<HeaderArtifact>,
    macros: Rc<header_unit::MacroInputs>,
    lookups: Rc<Vec<HeaderLookup>>,
}

#[derive(Clone, Debug)]
struct HeaderFile {
    id: FileId,
    system: bool,
    extern_c: bool,
    spelling: String,
    identity: String,
    /// The identity came from a disk path, including an exporter's path
    /// whose bytes now live in a recorded fallback buffer.
    disk_backed: bool,
}

#[derive(Clone, Debug)]
struct HeaderArtifact {
    path: String,
    size: u64,
    digest: u128,
    has_imports: bool,
    replay: Option<usize>,
}

impl HeaderArtifact {
    fn same_bytes(&self, other: &Self) -> bool {
        (self.size, self.digest) == (other.size, other.digest)
    }
}

type IncludeResolution = (ResolvedInclude, Option<String>);

/// The spelling and search rank of a file in a header-unit capsule.
pub(crate) struct RecordedHeaderSpelling {
    pub(crate) name: String,
    pub(crate) gcc_name: Option<String>,
    pub(crate) lookup_index: Option<u32>,
}

#[derive(Debug)]
enum HeaderIncludeSpelling {
    NotEntered,
    Live,
    Recorded,
}

#[derive(Debug)]
enum HeaderLookup {
    Include {
        request: IncludeRequest,
        resolution: Option<IncludeResolution>,
        spelling: HeaderIncludeSpelling,
    },
    Embed(EmbedRequest, Option<Vec<u8>>),
    HeaderImport(String, HeaderFile),
    ModuleImport(String, Option<PathBuf>),
}

fn is_pcm(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "pcm")
}

impl std::fmt::Debug for UnitSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnitSave").field("key", &self.key).finish_non_exhaustive()
    }
}

/// True if `text` has a line starting with `module`, `import` or `export`
/// followed by a non-identifier character: a cheap upper bound for "this
/// file contains a module or import directive".
pub fn has_module_lines(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim_start();
        ["module", "import", "export"].iter().any(|k| {
            l.strip_prefix(k).is_some_and(|r| {
                r.chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
            })
        })
    })
}

impl Preprocessor<'_, '_> {
    /// With modules enabled, reads a module or import directive whose
    /// first token `t` (`export`, `module`, `import`) was just lexed and
    /// whose next token is `kw` (`module` / `import`) if `t` is `export`;
    /// queues its marker and performs the import.
    pub(crate) fn module_directive(&mut self, t: Token, export: bool, import: bool) {
        self.start_directive(t.span.lo);
        if self.record.is_some() {
            self.rec_import_at = t.span.lo;
        }
        let kw_span = if export { self.lex_unexpanded().tok.span } else { t.span };
        let kw = if import { "import" } else { "module" };
        let mut parts = DirectiveParts::default();
        let kind = self.read_directive_body(import, kw, &mut parts);
        let after_directive = if self.unit_pre_directive { self.unit_first_hash } else { None };
        let mut d = ModuleDirective {
            span: t.span,
            export,
            kw: kw_span,
            kind,
            after_directive,
            end: None,
            parts,
        };
        // clang `err_module_decl_in_header_unit`: a header unit has no
        // module declaration (its own, at include depth 0 or not).
        if !import
            && !matches!(d.kind, DirectiveKind::Invalid)
            && self
                .modules
                .as_ref()
                .is_some_and(|m| m.opts.header_unit.is_some() && m.building.is_empty())
        {
            self.emit(Diag::new(DiagId::pp_module_decl_in_header_unit, kw_span));
            d.kind = DirectiveKind::Invalid;
        }
        if matches!(d.kind, DirectiveKind::Invalid) {
            self.finish_directive();
        } else {
            self.end_directive_at_semi();
        }
        if self.rec_hu != u32::MAX {
            // A header-unit import's row ends at its `;` (or its line's end).
            let end = match (&d.kind, self.cur_file_ref()) {
                (DirectiveKind::Invalid, _) | (_, None) => self.dir_end,
                (_, Some(f)) => f.base.with_offset(f.lx.offset()),
            };
            let hu = std::mem::replace(&mut self.rec_hu, u32::MAX);
            let exp0 = std::mem::replace(&mut self.rec_inc_exp0, u32::MAX);
            if let Some(r) = self.record.as_deref_mut() {
                r.set_inc_end(hu, end);
                r.attach_inc_reads(hu, exp0, self.interner);
            }
            if matches!(d.kind, DirectiveKind::Import { header: true, .. }) {
                self.rec_hu = hu;
            }
        }
        d.end = self.main_directive_end();
        let perform = match &d.kind {
            DirectiveKind::Module { name, partition, name_span } => {
                if let Some(m) = &mut self.modules {
                    m.module = Some(name.clone());
                    if m.building.is_empty() && m.main_unit.is_none() {
                        let key = match partition {
                            Some(p) => format!("{name}:{p}"),
                            None => name.clone(),
                        };
                        let kind = match (export, partition.is_some()) {
                            (true, false) => Some(UnitKind::Interface),
                            (true, true) => Some(UnitKind::InterfacePartition),
                            (false, true) => Some(UnitKind::ImplementationPartition),
                            (false, false) => None,
                        };
                        m.main_unit = Some((key, kind));
                    }
                }
                // [module.unit]/8: an implementation unit implicitly
                // imports its primary interface.
                (!export && partition.is_none()).then(|| (name.clone(), *name_span))
            }
            DirectiveKind::Import { key, header: false, name_span, .. }
                if !key.starts_with(':') =>
            {
                Some((key.clone(), *name_span))
            }
            _ => None,
        };
        let header = match &d.kind {
            DirectiveKind::Import { header: true, key, display, name_span } => {
                Some((key.clone(), display.clone(), *name_span))
            }
            _ => None,
        };
        self.queue(Marker::Module { span: t.span, export, import, directive: Some(d) });
        if let Some(m) = self.modules.as_mut().filter(|m| m.opts.scan) {
            // Scanning records what the unit needs and reads nothing.
            if let Some((key, _)) = perform
                && !m.scanned.contains(&key)
            {
                m.scanned.push(key);
            }
            // A header unit is built from its source: its macros decide
            // what follows, and its files are dependencies (§11.9).
            if let Some((key, display, span)) = header {
                self.import_header(key, &display, span);
            }
            return;
        }
        if let Some((key, span)) = perform {
            self.import_module(&key, span);
        }
        if let Some((key, display, span)) = header {
            self.import_header(key, &display, span);
        }
    }

    /// The offset just past the newline ending the directive just read,
    /// when it is the main unit's own, in its main file at include depth
    /// 0 with no token lexed ahead ([`ModuleDirective::end`]).
    fn main_directive_end(&self) -> Option<u32> {
        let m = self.modules.as_ref()?;
        if !m.building.is_empty() || self.include_depth != 0 {
            return None;
        }
        let Some(Frame::File(f)) = self.frames.last() else { return None };
        if Some(f.file) != self.main_file || !f.back.is_empty() {
            return None;
        }
        // The directive ends after its `;`; the rest of its line may hold
        // blanks and a `//` comment. Anything else on the line (`import M;
        // int x;`) leaves the end unknown, so the image falls back.
        let off = f.lx.offset() as usize;
        let text = self.sm.text(f.file).as_bytes();
        let mut i = off + text.get(off..)?.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        if text.get(i..).is_some_and(|r| r.starts_with(b"//")) {
            i += text[i..].iter().take_while(|&&c| c != b'\n' && c != b'\r').count();
        }
        let rest = &text[i..];
        let end = if rest.starts_with(b"\r\n") {
            i + 2
        } else if rest.starts_with(b"\n") || rest.starts_with(b"\r") {
            i + 1
        } else if rest.is_empty() {
            i
        } else {
            return None;
        };
        u32::try_from(end).ok()
    }

    /// A directive starting at `at` in the current file, at include depth
    /// 0: records the unit's first directive and whether one that may not
    /// precede a module directive was seen (`exempt`: a null directive or
    /// a line marker).
    pub(crate) fn note_unit_directive(&mut self, at: Loc, dir: Option<Dir>, exempt: bool) {
        if self.cur_file_ref().is_none_or(|f| self.is_builtin_file(f.file)) {
            return;
        }
        self.unit_first_hash.get_or_insert(at);
        let allowed = matches!(
            dir,
            None | Some(
                Dir::Line | Dir::Pragma | Dir::Error | Dir::Warning | Dir::Ident | Dir::Sccs
            )
        );
        if !exempt && !allowed {
            self.unit_pre_directive = true;
        }
    }

    /// The directive after `module` / `import`, through the `;`; notes
    /// the ranges of its parts in `parts`.
    fn read_directive_body(
        &mut self,
        import: bool,
        kw: &str,
        parts: &mut DirectiveParts,
    ) -> DirectiveKind {
        let mut t = self.lex_unexpanded().tok;
        let kind = match t.kind {
            TokKind::Punct(Punct::Semi) if !import => {
                parts.semi = t.span;
                return DirectiveKind::GlobalFragment;
            }
            TokKind::Punct(Punct::Less) | TokKind::StringLit(_) | TokKind::HeaderName if import => {
                self.unlex_file_tok(t);
                match self.read_header_import() {
                    Some(k) => {
                        if let DirectiveKind::Import { name_span, .. } = &k {
                            parts.name = *name_span;
                        }
                        k
                    }
                    None => return DirectiveKind::Invalid,
                }
            }
            TokKind::Punct(Punct::Colon) => {
                let colon = t.span;
                let c = self.lex_unexpanded().tok;
                if !import
                    && let TokKind::Identifier(s) = c.kind
                    && self.interner.as_str(s) == "private"
                {
                    DirectiveKind::Private { span: c.span }
                } else {
                    t = c;
                    let Some((p, ps)) = self.read_module_name(&mut t, kw) else {
                        return DirectiveKind::Invalid;
                    };
                    parts.partition = Span::new(colon.lo, ps.hi);
                    self.unlex_file_tok(t);
                    match self.modules.as_ref().and_then(|m| m.module.clone()) {
                        Some(m) if import => DirectiveKind::Import {
                            key: format!("{m}:{p}"),
                            display: format!(":{p}"),
                            header: false,
                            name_span: c.span,
                        },
                        _ if import => DirectiveKind::Import {
                            key: format!(":{p}"),
                            display: format!(":{p}"),
                            header: false,
                            name_span: c.span,
                        },
                        _ => {
                            self.emit(Diag::new(DiagId::pp_module_expected_name, c.span).arg(kw));
                            return DirectiveKind::Invalid;
                        }
                    }
                }
            }
            _ => {
                if !import {
                    self.skip_prohibited_module_attrs(&mut t);
                }
                let at = t.span;
                let Some((name, ns)) = self.read_module_name(&mut t, kw) else {
                    return DirectiveKind::Invalid;
                };
                parts.name = ns;
                let mut partition = None;
                if t.kind == TokKind::Punct(Punct::Colon) {
                    let colon = t.span;
                    t = self.lex_unexpanded().tok;
                    let Some((p, ps)) = self.read_module_name(&mut t, kw) else {
                        return DirectiveKind::Invalid;
                    };
                    parts.partition = Span::new(colon.lo, ps.hi);
                    partition = Some(p);
                }
                self.unlex_file_tok(t);
                if import {
                    let key = match &partition {
                        Some(p) => format!("{name}:{p}"),
                        None => name,
                    };
                    DirectiveKind::Import {
                        display: key.clone(),
                        key,
                        header: false,
                        name_span: at,
                    }
                } else {
                    DirectiveKind::Module { name, partition, name_span: at }
                }
            }
        };
        (parts.attrs, parts.semi) = self.skip_to_semi();
        kind
    }

    /// `[module.unit]/1`: diagnoses and skips any attribute-specifier-seq
    /// (`alignas(...)` or `[[...]]`) written before the module-name.
    fn skip_prohibited_module_attrs(&mut self, t: &mut Token) {
        loop {
            match t.kind {
                TokKind::Identifier(s) if self.interner.as_str(s) == "alignas" => {
                    self.emit(Diag::new(DiagId::parse_attributes_not_allowed, t.span));
                    let next = self.lex_unexpanded().tok;
                    if next.kind == TokKind::Punct(Punct::LParen) {
                        let mut depth = 1u32;
                        while depth > 0 {
                            let tok = self.lex_unexpanded().tok;
                            match tok.kind {
                                TokKind::Punct(Punct::LParen) => depth += 1,
                                TokKind::Punct(Punct::RParen) => depth -= 1,
                                TokKind::Eod | TokKind::Eof => {
                                    self.unlex_file_tok(tok);
                                    break;
                                }
                                _ => {}
                            }
                        }
                        *t = self.lex_unexpanded().tok;
                    } else {
                        *t = next;
                    }
                }
                TokKind::Punct(Punct::LSquare) => {
                    let next = self.lex_unexpanded().tok;
                    if next.kind == TokKind::Punct(Punct::LSquare) {
                        self.emit(Diag::new(DiagId::parse_attributes_not_allowed, t.span));
                        let mut depth = 2u32;
                        while depth > 0 {
                            let tok = self.lex_unexpanded().tok;
                            match tok.kind {
                                TokKind::Punct(Punct::LSquare) => depth += 1,
                                TokKind::Punct(Punct::RSquare) => depth -= 1,
                                TokKind::Eod | TokKind::Eof => {
                                    self.unlex_file_tok(tok);
                                    break;
                                }
                                _ => {}
                            }
                        }
                        *t = self.lex_unexpanded().tok;
                    } else {
                        self.unlex_file_tok(next);
                        break;
                    }
                }
                _ => break,
            }
        }
    }

    /// `M.N` starting at `t`, and its range; leaves the token after it in
    /// `t`. The
    /// components are no tokens the parser sees: the image gate does not
    /// count them as seen (spec/modules.md §11.11, "ODR merging").
    fn read_module_name(&mut self, t: &mut Token, kw: &str) -> Option<(String, Span)> {
        let start = t.span;
        let mut name = String::new();
        loop {
            let last = t.span;
            let TokKind::Identifier(s) = t.kind else {
                self.emit(Diag::new(DiagId::pp_module_expected_name, t.span).arg(kw));
                self.unlex_file_tok(*t);
                let _ = self.skip_to_semi();
                return None;
            };
            self.note_header_macro_read(s, true);
            if self.macros.get(s).is_some_and(|d| !d.function_like) {
                let sp = self.interner.as_str(s).to_string();
                self.emit(Diag::new(DiagId::pp_module_name_is_macro, t.span).arg(sp));
            }
            name.push_str(self.interner.as_str(s));
            *t = self.lex_unexpanded().tok;
            if t.kind != TokKind::Punct(Punct::Period) {
                return Some((name, Span::new(start.lo, last.hi)));
            }
            name.push('.');
            *t = self.lex_unexpanded().tok;
        }
    }

    /// Skips attributes to the `;` (diagnosing a missing one): the range
    /// of the tokens skipped and the `;` ([`Span::INVALID`] for none).
    fn skip_to_semi(&mut self) -> (Span, Span) {
        let mut depth = 0u32;
        let mut skipped = Span::INVALID;
        loop {
            let t = self.lex_unexpanded().tok;
            match t.kind {
                TokKind::Punct(Punct::Semi) if depth == 0 => return (skipped, t.span),
                TokKind::Eod | TokKind::Eof => {
                    self.emit(Diag::new(DiagId::pp_module_expected_semi, t.span));
                    return (skipped, Span::INVALID);
                }
                TokKind::Punct(Punct::LSquare | Punct::LParen) => depth += 1,
                TokKind::Punct(Punct::RSquare | Punct::RParen) => depth = depth.saturating_sub(1),
                _ => {}
            }
            let lo = if skipped.lo.is_valid() { skipped.lo } else { t.span.lo };
            skipped = Span::new(lo, t.span.hi);
        }
    }

    /// `import <h>;` / `import "h";`: resolves the header like
    /// `#include`.
    fn read_header_import(&mut self) -> Option<DirectiveKind> {
        use crate::record::{IncKind, IncOutcome};
        let start = self.rec_inc_start();
        let ft = match self.lex_header_name() {
            Ok(ft) => ft,
            Err(t) => {
                self.rec_inc_name(IncKind::HeaderImport, &t, false, start);
                return None;
            }
        };
        if ft.kind() != TokKind::HeaderName {
            self.emit(Diag::new(DiagId::pp_include_expects_file, ft.tok.span));
            self.rec_inc_name(IncKind::HeaderImport, &ft, false, start);
            return None;
        }
        let ok = self.record.is_some() && self.include_name_ok(&ft.tok);
        let ri = self.rec_inc_name(IncKind::HeaderImport, &ft, ok, start);
        let (name, angled) = self.include_name(&ft.tok, ft.tok.span)?;
        let req = IncludeRequest {
            kind: IncludeKind::Include,
            name,
            angled,
            includer: self.includer(),
            lookup_from: None,
            name_span: ft.tok.span,
            directive_span: ft.tok.span,
        };
        let res = self.resolve_include(&req).map(|(r, _)| r);
        self.callbacks.inclusion_directive(&req, res.as_ref());
        let Some(r) = res else {
            self.rec_inc_outcome(ri, IncOutcome::NotFound, None, None, false);
            self.emit(Diag::new(DiagId::pp_file_not_found, ft.tok.span).arg(&req.name));
            return None;
        };
        self.rec_inc_outcome(ri, IncOutcome::Imported, Some(r.file), r.lookup_index, r.system);
        let display = self.spelling(&ft.tok).into_owned();
        let key = format!("\"{}", self.sm.file_name(r.file));
        let ctx = self.unit_ctx();
        let (identity, disk_backed) = self.header_identity(r.file, ctx);
        let m = self.modules.as_mut()?;
        let disk = m.recorded_disk_files.get(&r.file).copied().unwrap_or(r.file);
        let first = self.sm.original_file_id(disk);
        let key = m.header_keys.entry(first).or_insert(key).clone();
        m.header_files.insert(
            key.clone(),
            HeaderFile {
                id: r.file,
                system: r.system,
                extern_c: r.extern_c,
                spelling: r.path.unwrap_or_else(|| self.sm.file_name(r.file).to_owned()),
                identity,
                disk_backed,
            },
        );
        Some(DirectiveKind::Import { key, display, header: true, name_span: ft.tok.span })
    }

    /// The canonical path used by the explicit header-unit PCM map.
    /// A recorded fallback gets the exporter path from its capsule.
    fn header_identity(&self, file: FileId, ctx: Ctx) -> (String, bool) {
        let key_for = |path: &Path| {
            let canonical = self.sm.canonical_loaded_path(path);
            let path = canonical.as_deref().unwrap_or(path);
            format!("\"{}", path.display())
        };
        if let Ctx::Replay(i) = ctx
            && let Some(r) = self.modules.as_ref().and_then(|m| m.replays.get(i))
            && let Some(&idx) = r.index.get(&file)
            && let Some((_, disk_path, _)) = r.files.get(idx as usize)
            && !disk_path.is_empty()
        {
            return (key_for(Path::new(disk_path)), true);
        }
        match self.sm.disk_path(file) {
            Some(path) => (key_for(&path), true),
            None => (format!("\"{}", self.sm.file_name(file)), false),
        }
    }

    /// The module file or interface source of module `name`
    /// (spec/modules.md §2, §11.6).
    fn find_module(&self, name: &str) -> Option<PathBuf> {
        self.find_module_where(name, None).map(|(p, _)| p)
    }

    /// [`find_module`](Self::find_module), with where it was found; the
    /// files it asked about, and whether each is one, are pushed to
    /// `probes` in order (WP-3276).
    fn find_module_where(
        &self,
        name: &str,
        mut probes: Option<&mut Vec<(PathBuf, bool)>>,
    ) -> Option<(PathBuf, Found)> {
        let mut probe = |p: &Path| {
            // Through the overlay, if any (spec/source.md "Overlay").
            let hit = self.sm.is_regular_file(p);
            if let Some(v) = probes.as_deref_mut() {
                v.push((p.to_path_buf(), hit));
            }
            hit
        };
        let m = self.modules.as_ref()?;
        let o = &m.opts;
        if let Some((_, p)) = o.module_files.iter().rev().find(|(n, _)| n == name) {
            return Some((p.clone(), Found::ModuleFile));
        }
        let stem = name.replace(':', "-");
        for dir in &o.prebuilt_paths {
            for ext in ["pcm", "cppm", "ixx", "cpp"] {
                let p = dir.join(format!("{stem}.{ext}"));
                if probe(&p) {
                    return Some((p, Found::Prebuilt));
                }
            }
        }
        // The paths the module files read so far recorded for their
        // imports (clang reads the module files a BMI names).
        for r in m.replays.iter().rev() {
            if let Some((_, p)) = r.imports.iter().find(|(n, _)| n == name) {
                return Some((PathBuf::from(p), Found::Recorded));
            }
        }
        if matches!(name, "std" | "std.compat")
            && let Some(d) = &o.std_dir
        {
            let p = d.join(format!("{name}.cppm"));
            if probe(&p) {
                return Some((p, Found::StdDir));
            }
        }
        None
    }

    /// Records the module probes of an `import` in the lookup log, if it
    /// is recorded (WP-3276, spec/pp.md "Lookup log"): each candidate
    /// joined onto the working directory, as a dependency file names a
    /// prebuilt-path find (`./` kept).
    fn record_module_probes(&mut self, probes: Vec<(PathBuf, bool)>) {
        if probes.is_empty() {
            return;
        }
        let cwd = self.sm.work_dir().current().ok();
        for (p, hit) in probes {
            let p = match &cwd {
                Some(cwd) if p.is_relative() => cwd.join(&p),
                _ => p,
            };
            self.resolver.record_module_probe(&p.display().to_string(), hit);
        }
    }

    /// The module file the toolchain cache gives for `std` or
    /// `std.compat` when `path` is libc++'s own source of it
    /// (spec/modules.md §11.12), else `path`. `std.compat` imports `std`,
    /// so it is taken from the cache only when `std` is libc++'s too.
    fn cached_std(&self, key: &str, path: &Path) -> Option<StdModuleFile> {
        let m = self.modules.as_ref()?;
        let (Some(cache), Some(dir)) = (&m.opts.std_cache, &m.opts.std_dir) else { return None };
        let source = |name: &str| dir.join(format!("{name}.cppm"));
        if !matches!(key, "std" | "std.compat") || path != source(key) {
            return None;
        }
        if key == "std.compat" && self.find_module("std") != Some(source("std")) {
            return None;
        }
        let cache = Rc::clone(&cache.0);
        cache.find(key, path)
    }

    /// Imports named module (or partition) `key`: from a module file
    /// (spec/modules.md §11) or from its source (§1).
    fn import_module(&mut self, key: &str, span: Span) {
        if self.in_header_unit() {
            let path = self.module_buffer(key).is_none().then(|| self.find_module(key)).flatten();
            self.note_header_lookup(HeaderLookup::ModuleImport(key.to_owned(), path));
        }
        if self.already_built(key, span) {
            return;
        }
        if let Some(file) = self.module_buffer(key) {
            self.import_module_buffer(key, file, span);
            return;
        }
        let mut probes = Vec::new();
        let found = self.find_module_where(key, Some(&mut probes));
        self.record_module_probes(probes);
        let Some((source, found)) = found else {
            self.emit(Diag::new(DiagId::pp_module_not_found, span).arg(key));
            return;
        };
        // A module file records the path it found, never the cache's: an
        // importer of it looks the cache up again (§11.12).
        if self.unit_ctx() == Ctx::Main
            && let Some(rec) = self.modules.as_mut().and_then(|m| m.record.as_mut())
            && !rec.imports.iter().any(|(k, _)| k == key)
        {
            rec.imports.push((key.to_owned(), source.display().to_string()));
        }
        if let Some(entry) = self.cached_std(key, &source) {
            self.import_cached_std(key, &source, entry, span);
            return;
        }
        let path = source;
        let shown = path.display().to_string();
        match bmi::sniff(&self.sm.work_dir().join(&path)) {
            bmi::Sniffed::Kiln => {
                // Named in a dependency file as clang names it: a
                // prebuilt-path find joined onto the working directory
                // as spelled, `./` kept (clang `getPrebuiltModuleFileName`
                // then `makeAbsolute`).
                let dep_path = match found {
                    Found::Prebuilt if path.is_relative() => self
                        .sm
                        .work_dir()
                        .current()
                        .map_or_else(|_| path.clone(), |cwd| cwd.join(&path)),
                    _ => path.clone(),
                };
                self.callbacks.module_file_read(&ModuleFileRead {
                    path: &dep_path.display().to_string(),
                    module: key,
                    cache_inputs: None,
                });
                let read = bmi::read_file_with_digest(&self.sm.work_dir().join(&path));
                let Some(c) = self.load_capsule(&shown, read, Some(key), span) else { return };
                self.begin_capsule_unit(key.to_owned(), shown, c, span);
            }
            bmi::Sniffed::Clang => {
                self.emit(Diag::new(DiagId::pp_module_file_clang, span).arg(shown));
            }
            bmi::Sniffed::Missing if is_pcm(&path) => {
                self.emit(Diag::new(DiagId::pp_module_file_not_found, span).arg(shown));
            }
            // A `.pcm` is never read as a module source (§11.4).
            bmi::Sniffed::Source if is_pcm(&path) => {
                self.emit(Diag::new(DiagId::pp_not_module_file, span).arg(shown));
            }
            bmi::Sniffed::Source | bmi::Sniffed::Missing => self.import_source(key, &path, span),
        }
    }

    /// Imports module `key` from its source `path`.
    fn import_source(&mut self, key: &str, path: &Path, span: Span) {
        if let Ok(file) = self.sm.load_file(path) {
            self.begin_unit(key.to_owned(), false, file, span, None);
        } else {
            self.emit(Diag::new(DiagId::pp_file_not_found, span).arg(path.display()));
        }
    }

    /// Imports module `key`, whose source is `source`, from the `std`
    /// cache's `entry`. An entry that is not a module file this compile can
    /// read ([`Self::check_capsule`]) is no error, whatever the reason
    /// (it is damaged, or another build replaced it or a pruner removed it
    /// since it was looked up): the cache gets one chance to build it
    /// again, else the module is built from its source (§11.12).
    fn import_cached_std(&mut self, key: &str, source: &Path, entry: StdModuleFile, span: Span) {
        let Some(cache) = self.modules.as_ref().and_then(|m| m.opts.std_cache.clone()) else {
            return self.import_source(key, source, span);
        };
        let mut next = Some(entry);
        for _ in 0..2 {
            let Some(entry) = next else { break };
            let path = entry.path.display().to_string();
            let read = bmi::read_file_with_digest(&self.sm.work_dir().join(&entry.path));
            match self.check_capsule(&path, read, Some(key), span) {
                Ok(read) => {
                    self.callbacks.module_file_read(&ModuleFileRead {
                        path: &path,
                        module: key,
                        cache_inputs: Some(&entry.inputs),
                    });
                    if let Some(c) = self.admit_capsule(&path, read, span) {
                        cache.0.used(key);
                        self.begin_capsule_unit(key.to_owned(), path, c, span);
                    }
                    return;
                }
                Err(why) => {
                    let why: Vec<String> = why.iter().map(Diag::message).collect();
                    next = cache.0.refused(key, source, &why.join("; "));
                }
            }
        }
        self.import_source(key, source, span);
    }

    /// The buffer [`ModuleOptions::module_buffers`] gives for module (or
    /// partition) `key`, the last entry of that name (spec/modules.md §2
    /// item 0).
    fn module_buffer(&self, key: &str) -> Option<FileId> {
        let m = self.modules.as_ref()?;
        m.opts.module_buffers.iter().rev().find(|(n, _)| n == key).map(|&(_, f)| f)
    }

    /// Imports module `key` from the in-memory buffer `file` (WP-2824,
    /// spec/modules.md §2 item 0): a source, never sniffed or loaded, no
    /// path asked of the host. A module file being recorded for the main
    /// unit would name the buffer as the import's path, which no importer
    /// of that module file can find (and a host file of that name could
    /// stand for it): the import is refused there, the unit still built.
    fn import_module_buffer(&mut self, key: &str, file: FileId, span: Span) {
        if self.unit_ctx() == Ctx::Main && self.modules.as_ref().is_some_and(|m| m.record.is_some())
        {
            let name = self.sm.file_name(file).to_owned();
            self.emit(Diag::new(DiagId::pp_module_buffer_recorded, span).arg(key).arg(name));
        }
        self.begin_unit(key.to_owned(), false, file, span, None);
    }

    /// Checks the module file `path` as read (`read`), expected to hold
    /// module `expected` when that is known (spec/modules.md §11.4); every
    /// failure is diagnosed at `span`.
    fn load_capsule(
        &mut self,
        path: &str,
        read: Result<(Capsule, u64, u128), BmiError>,
        expected: Option<&str>,
        span: Span,
    ) -> Option<Capsule> {
        match self.check_capsule(path, read, expected, span) {
            Ok(read) => self.admit_capsule(path, read, span),
            Err(why) => {
                for d in why {
                    self.emit(d);
                }
                None
            }
        }
    }

    /// The one check of a module file: every way to one (`-fmodule-file=`,
    /// a prebuilt path, the path another module file recorded, a header
    /// unit's, the `std` cache's, a `.pcm` input) comes through here, and
    /// its sections, the declaration image among them, are read only after
    /// it. An error is what to report at `span`.
    fn check_capsule(
        &self,
        path: &str,
        read: Result<(Capsule, u64, u128), BmiError>,
        expected: Option<&str>,
        span: Span,
    ) -> Result<(Capsule, u64, u128), Vec<Diag>> {
        let new = |id| Diag::new(id, span).arg(path);
        let read = read.map_err(|e| {
            vec![match e {
                BmiError::NotKiln { clang: true } => new(DiagId::pp_module_file_clang),
                BmiError::NotKiln { clang: false } => new(DiagId::pp_not_module_file),
                BmiError::Format(v) => new(DiagId::pp_module_file_format)
                    .arg(v.to_string())
                    .arg(bmi::FORMAT_VERSION.to_string()),
                BmiError::Corrupt(why) => new(DiagId::pp_module_file_corrupt).arg(why),
            }]
        })?;
        let c = &read.0;
        if c.version != bmi::KILN_VERSION {
            let d = new(DiagId::pp_module_file_version).arg(&c.version).arg(bmi::KILN_VERSION);
            return Err(vec![d]);
        }
        let build = self.modules.as_ref().map_or("", |m| m.opts.build.as_str());
        if !bmi::same_build(&c.build, build) {
            // The writer is not at fault when the reader has no identity:
            // building the file again would not help.
            return Err(vec![if build.is_empty() {
                new(DiagId::pp_module_file_no_build)
            } else {
                let writer = if c.build.is_empty() { "unknown" } else { c.build.as_str() };
                new(DiagId::pp_module_file_build).arg(writer).arg(build)
            }]);
        }
        if let Some(e) = expected
            && c.module != e
        {
            return Err(vec![new(DiagId::pp_module_file_wrong_module).arg(&c.module).arg(e)]);
        }
        let current = self.modules.as_ref().map_or(&[][..], |m| &m.opts.fingerprint);
        let mut diffs: Vec<Diag> = bmi::mismatches(&c.fingerprint, current)
            .into_iter()
            .map(|(was, now)| new(DiagId::pp_module_file_config).arg(was).arg(now))
            .collect();
        if !diffs.is_empty() {
            diffs.push(new(DiagId::pp_module_file_config_mismatch));
            return Err(diffs);
        }
        // The same build with other data beside it: another resource
        // directory (WP-5749).
        if let Some((was, now)) = bmi::other_predefines(&c.fingerprint, current) {
            let of = |data: &str| format!("{build}, predefined macros {data}");
            return Err(vec![new(DiagId::pp_module_file_build).arg(of(&was)).arg(of(&now))]);
        }
        Ok(read)
    }

    /// Takes the checked module file `path` into the compile, unless the
    /// run's overlay touches it (an error at `span`).
    fn admit_capsule(
        &mut self,
        path: &str,
        (c, bmi_size, bmi_digest): (Capsule, u64, u128),
        span: Span,
    ) -> Option<Capsule> {
        // The module file holds its inputs' text as it was built, which an
        // overlay of the run replaces or removes; it records its inputs but
        // not its lookups, which a file the overlay creates may change
        // (spec/source.md "Overlay": refused, not validated against the
        // overlay).
        if let Some(o) = self.sm.overlay() {
            if let Some(created) = o.created_paths().first() {
                let created = created.to_string_lossy();
                let d =
                    Diag::new(DiagId::pp_module_file_overlay_creates, span).arg(path).arg(created);
                self.emit(d);
                return None;
            }
            if let Some(f) =
                c.files.iter().find(|f| o.contains(&self.sm.work_dir().join_str(&f.path)))
            {
                let d = Diag::new(DiagId::pp_module_file_overlaid, span).arg(path).arg(&f.path);
                self.emit(d);
                return None;
            }
        }
        let resolved_bmi = self.sm.work_dir().join_str(path).into_owned();
        if let Some(m) = &mut self.modules {
            if !m.loaded_bmi_files.contains(&resolved_bmi) {
                m.loaded_bmi_files.push(resolved_bmi.clone());
            }
            if !m
                .loaded_bmis
                .iter()
                .any(|b| b.path == resolved_bmi && b.size == bmi_size && b.digest == bmi_digest)
            {
                m.loaded_bmis.push(LoadedBmi {
                    path: resolved_bmi,
                    size: bmi_size,
                    digest: bmi_digest,
                });
            }
        }
        Some(c)
    }

    /// Starts reading unit `key` from the module file `path`.
    fn begin_capsule_unit(&mut self, key: String, path: String, c: Capsule, span: Span) {
        if let Some(c) = self.try_image_unit(&key, &path, c, span) {
            self.replay_capsule_unit(key, None, path, c, span);
        }
    }

    /// Builds unit `key` from its module file's declaration image when
    /// `-fkiln-bmi-image` is on, the capsule has one and none of its
    /// declared names has been seen yet (spec/modules.md §11.11 "Part
    /// 2a", "ODR merging"): queues [`Marker::UnitBegin`] carrying the
    /// image and [`Marker::UnitEnd`], lexes nothing, and returns `None`.
    /// Otherwise returns the capsule to replay, without its image section.
    fn try_image_unit(
        &mut self,
        key: &str,
        path: &str,
        mut c: Capsule,
        span: Span,
    ) -> Option<Capsule> {
        let take = |c: &mut Capsule| {
            let i = c.sections.iter().position(|s| s.tag == bmi::SECTION_IMAGE)?;
            Some(c.sections.remove(i).bytes)
        };
        let on = self.modules.as_ref().is_some_and(|m| m.opts.image);
        let Some(bytes) = take(&mut c).filter(|_| on) else {
            return Some(c);
        };
        if c.files.is_empty() {
            self.log_image(key, Some("it has no main file".to_owned()));
            return Some(c);
        }
        // An image names its unit's main file; one that is not the
        // capsule's first file, or that declares a global-scope name the
        // importer may have declared there (§11.11 "Part 2a", ODR
        // merging), replays. A header that does not decode is used
        // anyway: sema then reports the file as corrupt ("The reader").
        if let Some(h) = bmi::image_header(&bytes) {
            if let Some(why) = self.image_version_mismatch(h.version) {
                self.log_image(key, Some(why));
                return Some(c);
            }
            if c.files[0].path != h.main {
                self.log_image(key, Some("its image names another main file".to_owned()));
                return Some(c);
            }
            if let Some(n) = h.gated.iter().find(|n| self.name_seen(n)) {
                self.log_image(key, Some(format!("its image declares '{n}', already seen")));
                return Some(c);
            }
            // S6: the unit's module and import directives replay first,
            // up to the preamble's end, where the image takes over
            // (§11.11 "Imports, partitions and using-declarations").
            if let Some(p) = h.preamble {
                let text = &c.files[0].text;
                if p as usize > text.len() || !text.is_char_boundary(p as usize) {
                    self.log_image(key, Some("its image has a bad preamble".to_owned()));
                    return Some(c);
                }
                let gated: Vec<String> = h.gated.iter().map(|&n| n.to_owned()).collect();
                let stop = ImageStop {
                    key: key.to_owned(),
                    path: path.to_owned(),
                    bytes,
                    preamble: p,
                    gated,
                    span,
                };
                self.replay_capsule_unit(key.to_owned(), None, path.to_owned(), c, span);
                self.set_image_stop(stop);
                return None;
            }
            if !c.imports.is_empty() {
                self.log_image(key, Some("it imports other units".to_owned()));
                return Some(c);
            }
            self.see_gated(&h.gated);
        } else if !c.imports.is_empty() {
            self.log_image(key, Some("it imports other units".to_owned()));
            return Some(c);
        }
        let (main_path, main_capsule_disk, main_text) =
            (c.files[0].path.clone(), c.files[0].disk_path.clone(), c.files[0].text.clone());
        let main_disk = bmi::image_header(&bytes)
            .and_then(|h| {
                h.files
                    .first()
                    .filter(|f| f.text.is_none() && !f.path.is_empty())
                    .map(|f| f.path.to_owned())
            })
            .or_else(|| (!main_capsule_disk.is_empty()).then_some(main_capsule_disk));
        let Some(main_file) = (match main_disk.as_deref() {
            Some(disk) => self.load_recorded_at(&main_path, disk, main_text),
            None => self.sm.add_recorded_copy(&main_path, main_text).ok(),
        }) else {
            self.emit(Diag::new(DiagId::pp_module_file_not_found, span).arg(path));
            return None;
        };
        // S7: the image's other files, without reading them; one that
        // changed replays (§11.11 "File table").
        let files = match bmi::image_header(&bytes) {
            Some(h) => match self.image_files(path, &h.files, main_file) {
                Ok(files) => files,
                Err(why) => {
                    self.log_image(key, Some(why));
                    return Some(c);
                }
            },
            None => vec![main_file],
        };
        self.log_image(key, None);
        let carried = take_carried(path, &mut c);
        drop(c);
        // Its purview is not preprocessed here (spec/pp.md "Preprocessing
        // record", stage 4): the record names the image instead.
        if let Some(r) = self.record.as_deref_mut() {
            r.image(key, span.lo, &files);
        }
        let image = Rc::new(bmi::ImageSection { path: path.to_owned(), bytes, files });
        let Some(m) = &mut self.modules else { return None };
        m.built.insert(key.to_owned(), Vec::new());
        self.queue(Marker::UnitBegin {
            key: key.to_owned(),
            header: false,
            span,
            carried,
            image: Some(image),
        });
        self.queue(Marker::UnitEnd { key: key.to_owned(), image: None });
        None
    }

    fn image_version_mismatch(&self, version: u32) -> Option<String> {
        let expected = self.modules.as_ref()?.opts.image_version?;
        (version != expected)
            .then(|| format!("its declaration image version is {version}, expected {expected}"))
    }

    /// Marks `names` (an image's gated names) seen from now on, so that a
    /// later import in the same lookahead whose image declares one of them
    /// replays instead.
    fn see_gated<S: AsRef<str>>(&mut self, names: &[S]) {
        for n in names {
            let s = self.interner.intern(n.as_ref());
            if let Some(g) = &mut self.name_gate {
                g.see(s);
            }
        }
    }

    /// Cuts the main file of the unit [`Self::replay_capsule_unit`] just
    /// entered at `stop.preamble` (S6): its lexer reads the preamble only,
    /// and [`Self::image_stop_reached`] decides at its end.
    fn set_image_stop(&mut self, stop: ImageStop) {
        let interner = self.interner;
        let opts = self.lex_opts;
        let sm = self.sm;
        let record = self.comment_handler.is_some();
        let unit_file = self.frames.iter_mut().rev().find_map(|f| match f {
            Frame::File(f) if f.unit.is_some() => Some(f),
            _ => None,
        });
        let Some(f) = unit_file else { return };
        f.lx = kiln_lex::Lexer::new_in_range(sm, interner, f.file, 0..stop.preamble, f.base, opts);
        if record {
            f.lx.set_record_comments(true);
        }
        f.image_stop = Some(Box::new(stop));
    }

    /// The main file of a unit cut by [`Self::set_image_stop`] reached the
    /// preamble's end (the top frame). With no conditional open and none of
    /// the image's gated names seen meanwhile (the preamble's imports may
    /// have declared one), the unit ends here and its image is built:
    /// returns true. Otherwise the lexer goes on through the rest of the
    /// file, and the unit replays.
    pub(crate) fn image_stop_reached(&mut self) -> bool {
        let Some(Frame::File(f)) = self.frames.last_mut() else { return false };
        let Some(stop) = f.image_stop.take() else { return false };
        let open = !f.conds.is_empty();
        let main = f.file;
        let mut why = if open {
            Some("its preamble ends in a conditional".to_owned())
        } else {
            stop.gated
                .iter()
                .find(|n| self.name_seen(n))
                .map(|n| format!("its image declares '{n}', already seen"))
        };
        let mut files = vec![main];
        if why.is_none()
            && let Some(h) = bmi::image_header(&stop.bytes)
        {
            match self.image_files(&stop.path, &h.files, main) {
                Ok(v) => files = v,
                Err(w) => why = Some(w),
            }
        }
        if let Some(why) = why {
            self.log_image(&stop.key, Some(why));
            let interner = self.interner;
            let opts = self.lex_opts;
            let sm = self.sm;
            let record = self.comment_handler.is_some();
            let Some(Frame::File(f)) = self.frames.last_mut() else { return false };
            let len = sm.text(f.file).len() as u32;
            f.lx = kiln_lex::Lexer::new_in_range(
                sm,
                interner,
                f.file,
                stop.preamble..len,
                f.base,
                opts,
            );
            if record {
                f.lx.set_record_comments(true);
            }
            return false;
        }
        self.see_gated(&stop.gated);
        self.log_image(&stop.key, None);
        if let Some(r) = self.record.as_deref_mut() {
            r.image(&stop.key, stop.span.lo, &files);
        }
        let Some(Frame::File(f)) = self.frames.last_mut() else { return false };
        let image = Rc::new(bmi::ImageSection { path: stop.path, bytes: stop.bytes, files });
        f.image_done = Some((image, stop.span));
        true
    }

    /// Whether the importer may have declared the name `n` at global
    /// namespace scope (spec/modules.md §11.11, "ODR merging"): an
    /// identifier token `n` reached the parser there
    /// ([`crate::name_gate::NameGate`]).
    fn name_seen(&self, n: &str) -> bool {
        let Some(g) = &self.name_gate else { return true };
        self.interner.get(n).is_some_and(|s| g.seen(s))
    }

    /// S7: the buffers of the file table `files` of the image of module
    /// file `path`, whose entry 0 is the unit's main file, loaded as
    /// `main` (spec/modules.md §11.11 "File table"). An in-memory entry
    /// becomes a buffer with its text; a file the importer has loaded must
    /// hold the recorded text; any other becomes a lazy buffer, read only
    /// when a diagnostic needs it, with the module file's copy as its
    /// fallback. `Err` is why the unit replays instead: a file that is
    /// missing or changed size, or a loaded one with other text.
    fn image_files(
        &self,
        path: &str,
        files: &[bmi::ImageFile<'_>],
        main: FileId,
    ) -> Result<Vec<FileId>, String> {
        use kiln_source::{LazyCopy, LazyFile};
        let changed = |n: &str| format!("'{n}' changed since the module file was built");
        let mut ids = Vec::with_capacity(files.len());
        for (i, f) in files.iter().enumerate() {
            if i == 0 {
                // The unit's own text is the module file's recorded copy,
                // as replay shows it.
                ids.push(main);
                continue;
            }
            let id = if let Some(t) = f.text {
                if f.name.starts_with('<') {
                    self.sm.add_virtual(f.name, t.to_owned()).map_err(|e| e.to_string())?
                } else {
                    self.sm.add_recorded_copy(f.name, t.to_owned()).map_err(|e| e.to_string())?
                }
            } else {
                let mp = self.sm.work_dir().join_str(path).into_owned();
                let name = f.name.to_owned();
                let copy: LazyCopy = Box::new(move || {
                    let c = bmi::read_file(&mp).ok()?;
                    c.files.into_iter().find(|c| c.path == name).map(|c| c.text)
                });
                match self.sm.add_lazy_file(f.name, Path::new(f.path), f.len, f.hash, Some(copy)) {
                    LazyFile::Added(id) => id,
                    LazyFile::Loaded(id) if self.sm.same_content(id, f.len, f.hash) => id,
                    LazyFile::Loaded(_) | LazyFile::Changed => return Err(changed(f.name)),
                    LazyFile::Missing => return Err(format!("'{}' is missing", f.name)),
                    LazyFile::Exhausted => {
                        return Err(kiln_source::LocSpaceExhausted.to_string());
                    }
                }
            };
            ids.push(id);
        }
        Ok(ids)
    }

    fn log_image(&mut self, key: &str, replayed: Option<String>) {
        if let Some(m) = &mut self.modules {
            m.image_log.push(ImageImport { key: key.to_owned(), replayed });
        }
    }

    /// The imports so far whose module file holds a declaration image,
    /// read with the image enabled: built from it, or replayed and why
    /// (spec/modules.md §11.11 "Part 2a").
    pub fn image_imports(&self) -> &[ImageImport] {
        self.modules.as_ref().map_or(&[], |m| &m.image_log)
    }

    /// Resolved paths of every module file (`.pcm`) successfully loaded during
    /// this preprocessing run (in load order, deduplicated).
    pub fn loaded_bmi_files(&self) -> &[PathBuf] {
        self.modules.as_ref().map_or(&[], |m| &m.loaded_bmi_files)
    }

    /// Load-time `(path, size, digest)` records for every module file (`.pcm`)
    /// successfully loaded during this preprocessing run, computed directly
    /// from the bytes read by the loader.
    pub fn loaded_bmis(&self) -> &[LoadedBmi] {
        self.modules.as_ref().map_or(&[], |m| &m.loaded_bmis)
    }

    /// Starts replaying unit `key` from the capsule `c` of module file
    /// `path` (§11.2).
    fn replay_capsule_unit(
        &mut self,
        key: String,
        header: Option<FileId>,
        path: String,
        mut c: Capsule,
        span: Span,
    ) {
        let builtin = self.sm.add_virtual("<built-in>", c.predefines.clone()).ok();
        let carried = take_carried(&path, &mut c);
        let Some(m) = &mut self.modules else { return };
        m.replays.push(Replay::new(path.clone(), c, builtin, Some(span)));
        let i = m.replays.len() - 1;
        let Some(file) = header.or_else(|| self.replay_file(i, 0)) else {
            self.emit(Diag::new(DiagId::pp_module_file_not_found, span).arg(path));
            return;
        };
        if header.is_some() {
            let r = &mut self.modules.as_mut().expect("header replay").replays[i];
            r.ids[0] = Some(file);
            r.index.insert(file, 0);
            r.files[0].2 = None;
        }
        self.begin_unit(key, header.is_some(), file, span, Some(i));
        if let Some(c) = carried {
            self.set_unit_carried(c);
        }
    }

    /// Attaches `c` to the [`Marker::UnitBegin`] just queued.
    fn set_unit_carried(&mut self, c: Rc<bmi::CarriedSection>) {
        let last = self.markers.iter_mut().rev().find(|m| matches!(m, Marker::UnitBegin { .. }));
        if let Some(Marker::UnitBegin { carried, .. }) = last {
            *carried = Some(c);
        }
    }

    /// The carried constants of a `.pcm` main input of kind 2
    /// (spec/modules.md §11.11), once.
    pub fn take_main_carried(&mut self) -> Option<Rc<bmi::CarriedSection>> {
        self.modules.as_mut()?.main_carried.take()
    }

    /// Enters the module file `path` (`bytes`) as the main unit: its main
    /// file under its own predefines, its lookups answered from its logs
    /// (a `.pcm` input, spec/modules.md §11.6). False after diagnosing a
    /// file that cannot be used; nothing is entered then.
    pub fn enter_main_capsule(&mut self, path: &str, bytes: &[u8]) -> bool {
        if self.modules.is_none() {
            // Modules are off before C++20, and a module file needs them.
            let d = Diag::new(DiagId::pp_module_file_config_mismatch, Span::INVALID).arg(path);
            self.emit(d);
            return false;
        }
        let Some(mut c) =
            self.load_capsule(path, bmi::read_with_digest(bytes), None, Span::INVALID)
        else {
            return false;
        };
        let builtin = self.sm.add_virtual("<built-in>", c.predefines.clone()).ok();
        let carried = take_carried(path, &mut c);
        let Some(m) = &mut self.modules else { return false };
        m.main_carried = carried;
        m.replays.push(Replay::new(path.to_owned(), c, builtin, None));
        let i = m.replays.len() - 1;
        m.main_replay = Some(i);
        m.builtin_file = builtin;
        // A module file is not recorded again.
        m.record = None;
        let Some(file) = self.replay_file(i, 0) else {
            self.emit(Diag::new(DiagId::pp_module_file_not_found, Span::INVALID).arg(path));
            return false;
        };
        self.main_file = Some(file);
        self.sm.set_main_file(file);
        if let Some(r) = self.record.as_deref_mut() {
            r.set_main_file(file);
        }
        self.push_file(file, None, None, None, false, false);
        if let Some(b) = builtin {
            self.push_file(b, None, None, None, false, false);
        }
        self.module_lines = has_module_lines(self.sm.text(file));
        true
    }

    /// The main unit's recorded inputs as a module file, when recording
    /// was requested ([`ModuleOptions::record`]) and the main unit is an
    /// importable module unit (spec/modules.md §11.2); `None` otherwise.
    /// Call once, after the unit was read to its end.
    pub fn take_capsule(&mut self) -> Option<Capsule> {
        let m = self.modules.as_mut()?;
        let rec = m.record.take()?;
        let (module, Some(kind)) = m.main_unit.clone()? else { return None };
        let predefines = m.builtin_file.map(|b| self.sm.text(b).to_owned()).unwrap_or_default();
        let fingerprint = m.opts.fingerprint.clone();
        // Command-line forced includes use the predefines buffer, without
        // a physical includer in the log.
        let forced_inputs = rec.includes.iter().any(|e| e.key.includer == bmi::INCLUDER_NONE);
        let files = rec
            .files
            .iter()
            .map(|&f| CapsuleFile {
                path: self.sm.file_name(f).to_owned(),
                disk_path: self
                    .sm
                    .disk_path(f)
                    .and_then(|p| p.to_str().map(str::to_owned))
                    .unwrap_or_default(),
                text: self.sm.text(f).to_owned(),
            })
            .collect();
        Some(Capsule {
            version: bmi::KILN_VERSION.to_owned(),
            build: m.opts.build.clone(),
            module,
            kind,
            header_input_digest: if kind == UnitKind::HeaderUnit
                && !rec.varying_header_input
                && !forced_inputs
            {
                self.header_input_digest()
            } else {
                None
            },
            predefines,
            fingerprint,
            imports: rec.imports,
            files,
            includes: rec.includes,
            embeds: rec.embeds,
            sections: Vec::new(),
        })
    }

    /// Records that the producer's lookup sequence can depend on the run.
    /// This includes expansions reached through pasting and nested headers.
    pub(crate) fn note_varying_header_input(&mut self) {
        if let Some(rec) = self.modules.as_mut().and_then(|m| m.record.as_mut()) {
            rec.varying_header_input = true;
        }
    }

    /// The main unit's module declaration: its key (`M`, `M:P`) and, when
    /// it is importable, its kind. `None` before one was read or without
    /// one.
    pub fn main_module_unit(&self) -> Option<(String, Option<UnitKind>)> {
        self.modules.as_ref()?.main_unit.clone()
    }

    /// With [`ModuleOptions::scan`]: the named modules the main unit
    /// imports (`M`, `M:P`; an implementation unit's implicit import of
    /// its interface included), in order, without duplicates.
    pub fn scanned_imports(&self) -> &[String] {
        self.modules.as_ref().map_or(&[], |m| &m.scanned)
    }

    /// Whose lookups a request made now belongs to: that of the innermost
    /// named-module unit being read (header units belong to the unit that
    /// imports them).
    fn unit_ctx(&self) -> Ctx {
        let Some(m) = &self.modules else { return Ctx::Main };
        for (key, r) in m.building.iter().zip(&m.unit_replay).rev() {
            if key.starts_with('"') {
                continue;
            }
            return r.map_or(Ctx::Source, Ctx::Replay);
        }
        m.main_replay.map_or(Ctx::Main, Ctx::Replay)
    }

    /// True while preprocessing a unit replayed from a `.pcm` module file
    /// (where the TU's live header-search state does not apply).
    pub(crate) fn in_module_replay(&self) -> bool {
        matches!(self.unit_ctx(), Ctx::Replay(_))
            || self
                .modules
                .as_ref()
                .is_some_and(|m| m.unit_replay.last().is_some_and(Option::is_some))
    }

    /// The predefines buffer of the main unit or of a module file.
    pub(crate) fn is_builtin_file(&self, f: FileId) -> bool {
        self.modules.as_ref().is_some_and(|m| {
            m.builtin_file == Some(f) || m.replays.iter().any(|r| r.builtin == Some(f))
        })
    }

    /// Finds the header `req` names and its requested path when the search
    /// directory's spelling differs. A module replay reads its includes
    /// from the producer's lookup log, without searching the consumer's path.
    pub(crate) fn resolve_include(&mut self, req: &IncludeRequest) -> Option<IncludeResolution> {
        let res = self.resolve_include_in(self.unit_ctx(), req);
        if self.in_header_unit() {
            self.note_header_lookup(HeaderLookup::Include {
                request: req.clone(),
                resolution: res.clone(),
                spelling: HeaderIncludeSpelling::NotEntered,
            });
        }
        res
    }

    fn resolve_include_in(&mut self, ctx: Ctx, req: &IncludeRequest) -> Option<IncludeResolution> {
        match ctx {
            Ctx::Replay(i) => self.replay_include(i, req),
            ctx => {
                let res = self.resolver.resolve(self.sm, req);
                let requested = res.as_ref().and_then(|r| self.resolver.requested_path(req, r));
                if ctx == Ctx::Main
                    && let Some(rec) = self.modules.as_mut().and_then(|m| m.record.as_mut())
                {
                    let key = include_key(rec.includer(req.includer), req);
                    if rec.include_keys.insert(key.clone()) {
                        let hit = res.as_ref().map(|r| IncludeHit {
                            file: rec.file(r.file),
                            lookup_index: r.lookup_index,
                            system: r.system,
                            extern_c: r.extern_c,
                            path: requested.clone().or_else(|| r.path.clone()),
                        });
                        rec.includes.push(IncludeEntry { key, hit });
                    }
                }
                res.map(|r| (r, requested))
            }
        }
    }

    /// [`resolve_include`](Self::resolve_include) for `#embed` /
    /// `__has_embed`.
    pub(crate) fn resolve_embed_req(&mut self, req: &EmbedRequest) -> Option<EmbedData> {
        let res = self.resolve_embed_in(self.unit_ctx(), req);
        if self.in_header_unit() {
            let bytes = res.as_ref().map(|r| r.bytes.clone());
            self.note_header_lookup(HeaderLookup::Embed(req.clone(), bytes));
        }
        res
    }

    fn resolve_embed_in(&mut self, ctx: Ctx, req: &EmbedRequest) -> Option<EmbedData> {
        match ctx {
            Ctx::Replay(i) => {
                let r = self.modules.as_ref()?.replays.get(i)?;
                let key = embed_key(r.includer(req.includer), req);
                let bytes = r.embeds.get(&key)?.clone()?;
                Some(EmbedData { bytes, path: None, lookup: None, file: None })
            }
            ctx => {
                let res = self.resolver.resolve_embed(self.sm, req);
                if ctx == Ctx::Main
                    && let Some(rec) = self.modules.as_mut().and_then(|m| m.record.as_mut())
                {
                    let key = embed_key(rec.includer(req.includer), req);
                    if rec.embed_keys.insert(key.clone()) {
                        let bytes = res.as_ref().map(|d| d.bytes.clone());
                        rec.embeds.push(EmbedEntry { key, bytes });
                    }
                }
                res
            }
        }
    }

    fn replay_include(&mut self, i: usize, req: &IncludeRequest) -> Option<IncludeResolution> {
        let r = self.modules.as_ref()?.replays.get(i)?;
        let key = include_key(r.includer(req.includer), req);
        let hit = r.includes.get(&key)?.clone()?;
        let file = self.replay_file(i, hit.file)?;
        // The log keeps the original directory spelling. The header name
        // can contain its own slashes, so remove a separator only from the
        // prefix contributed by an indexed search directory.
        let realized = hit.lookup_index.and_then(|_| {
            let dir = hit.path.as_deref()?.strip_suffix(&req.name)?;
            dir.ends_with("//").then(|| crate::search::join_path(&dir[..dir.len() - 1], &req.name))
        });
        let (path, requested) =
            if realized.is_some() { (realized, hit.path) } else { (hit.path, None) };
        let result = ResolvedInclude {
            file,
            lookup_index: hit.lookup_index,
            system: hit.system,
            extern_c: hit.extern_c,
            path,
        };
        Some((result, requested))
    }

    /// For an include that resolves to the capsule's unchanged file,
    /// keep the spelling captured by the header-unit producer. Lookup
    /// and file contents still come from the live or enclosing resolver.
    pub(crate) fn recorded_header_spelling(
        &mut self,
        req: &IncludeRequest,
        file: FileId,
    ) -> Option<RecordedHeaderSpelling> {
        if !self.in_header_unit() {
            return None;
        }
        let m = self.modules.as_ref()?;
        let i = (*m.unit_replay.last()?)?;
        let r = &m.replays[i];
        let mut key = include_key(r.includer(req.includer), req);
        if matches!(req.kind, IncludeKind::IncludeNext)
            && let ReplayLookup::Recorded(rank) = self.cur_file_ref()?.replay_lookup
        {
            key.lookup_from = rank;
        }
        let hit = r.includes.get(&key)?.as_ref()?.clone();
        if self.replay_file(i, hit.file)? != file {
            return None;
        }
        let r = &self.modules.as_ref()?.replays[i];
        let gcc_name = if self.sm.source_path_style() == kiln_source::SourcePathStyle::Gcc {
            self.recorded_header_gcc_name(req, &hit, &r.files[hit.file as usize].1)
        } else {
            None
        };
        Some(RecordedHeaderSpelling {
            name: r.files.get(hit.file as usize)?.0.clone(),
            gcc_name,
            lookup_index: hit.lookup_index,
        })
    }

    /// Reconstruct the GCC spelling from the producer's requested path.
    /// A quoted include relative to its includer inherits that file's
    /// recorded directory. A system path can use a shorter canonical name.
    fn recorded_header_gcc_name(
        &self,
        req: &IncludeRequest,
        hit: &IncludeHit,
        disk_path: &str,
    ) -> Option<String> {
        let (path, system) = if req.name.starts_with('/') {
            (req.name.clone(), false)
        } else if !req.angled && hit.lookup_index.is_none() && req.includer.is_some() {
            let parent = self.cur_file_ref()?;
            let loc = self.sm.builtin_presumed_line_col(parent.base)?;
            let name = self.sm.builtin_presumed_file_name(&loc, parent.base);
            let dir = name.rfind('/').map_or("", |i| &name[..=i]);
            (format!("{dir}{}", req.name), parent.system)
        } else {
            (hit.path.clone()?, hit.system)
        };
        if system && !disk_path.is_empty() && disk_path.len() < path.len() {
            return Some(disk_path.to_owned());
        }
        Some(path)
    }

    #[inline]
    pub(crate) fn in_header_unit(&self) -> bool {
        self.modules
            .as_ref()
            .and_then(|m| m.building.last())
            .is_some_and(|key| key.starts_with('"'))
    }

    fn note_header_lookup(&mut self, lookup: HeaderLookup) {
        if let Some(inputs) = self.modules.as_mut().and_then(|m| {
            let key = m.building.last()?;
            m.header_inputs.get_mut(key)
        }) {
            Rc::get_mut(&mut inputs.lookups).expect("active header inputs are unique").push(lookup);
        }
    }

    pub(crate) fn note_header_include_spelling(&mut self, recorded: bool) {
        if !self.in_header_unit() {
            return;
        }
        if let Some(inputs) = self.modules.as_mut().and_then(|m| {
            let key = m.building.last()?;
            m.header_inputs.get_mut(key)
        }) && let Some(HeaderLookup::Include { spelling, .. }) =
            Rc::get_mut(&mut inputs.lookups).expect("active header inputs are unique").last_mut()
        {
            *spelling = if recorded {
                HeaderIncludeSpelling::Recorded
            } else {
                HeaderIncludeSpelling::Live
            };
        }
    }

    /// The `FileId` of file `idx` of replay `i`, loaded on first use: the
    /// file on disk when it still has the recorded text (sharing its
    /// `FileId` with the importer, for §6 dedup), else the recorded text
    /// as a buffer of the recorded name.
    fn replay_file(&mut self, i: usize, idx: u32) -> Option<FileId> {
        let m = self.modules.as_mut()?;
        let r = m.replays.get_mut(i)?;
        let k = idx as usize;
        if let Some(id) = *r.ids.get(k)? {
            return Some(id);
        }
        let (path, disk_path, text) = r.files.get_mut(k)?;
        let text = text.take()?;
        let path = path.clone();
        let disk_path = disk_path.clone();
        let id = if disk_path.is_empty() {
            self.sm.add_recorded_copy(&path, text).ok()?
        } else {
            self.load_recorded_at(&path, &disk_path, text)?
        };
        let r = self.modules.as_mut()?.replays.get_mut(i)?;
        r.ids[k] = Some(id);
        r.index.insert(id, idx);
        Some(id)
    }

    /// Loads a capsule file named `name`, anchored to its exporter absolute
    /// `disk_path`, recorded with `text`: the file itself when it still holds
    /// the recorded text (its `FileId` is then shared with any textual
    /// inclusion of it, §6); otherwise a recorded fallback copy under `name`
    /// (§11.3).
    fn load_recorded_at(&mut self, name: &str, disk_path: &str, text: String) -> Option<FileId> {
        let (text, disk) =
            match self.sm.load_regular_file_expecting_as(name, Path::new(disk_path), text) {
                Ok((id, None)) => return Some(id),
                Ok((id, Some(text))) if self.sm.text(id) == text => return Some(id),
                Ok((id, Some(text))) => (text, Some(id)),
                Err((_, text)) => (text, None),
            };
        let m = self.modules.as_mut()?;
        let copies = m.recorded_copies.entry((disk_path.to_owned(), name.to_owned())).or_default();
        let id = if let Some(&id) = copies.iter().find(|&&id| self.sm.text(id) == text) {
            id
        } else {
            let id = self.sm.add_recorded_copy(name, text).ok()?;
            copies.push(id);
            id
        };
        if let Some(disk) = disk {
            m.recorded_disk_files.insert(id, disk);
        }
        Some(id)
    }

    /// Imports the header unit `key` (resolved by `read_header_import`).
    fn import_header(&mut self, key: String, display: &str, span: Span) {
        // While recording: this import's row (outcome `Imported` unless the
        // unit is read from source below).
        let hu = std::mem::replace(&mut self.rec_hu, u32::MAX);
        let Some(source) = self.modules.as_ref().and_then(|m| m.header_files.get(&key)).cloned()
        else {
            return;
        };
        let ctx = self.header_context();
        if self.in_header_unit() {
            self.note_header_lookup(HeaderLookup::HeaderImport(key.clone(), source.clone()));
        }
        if let Some(defs) = self.modules.as_ref().and_then(|m| m.built.get(&key)).cloned() {
            if let Err(detail) =
                self.check_header_inputs(&key, &source, &ctx, span, &mut HashSet::new())
            {
                let prior = self.modules.as_ref().and_then(|m| m.header_inputs.get(&key));
                let mut diag =
                    Diag::new(DiagId::pp_header_unit_conflicting_inputs, span).arg(display);
                if let Some(inputs) = prior {
                    diag = diag.note("header unit first imported here", inputs.first_import);
                    if let Ctx::Replay(i) = inputs.context.resolver
                        && let Some(at) = self
                            .modules
                            .as_ref()
                            .and_then(|m| m.replays.get(i))
                            .and_then(|r| r.import_span)
                    {
                        diag = diag.note("this import loaded the earlier named module", at);
                    }
                }
                if let Ctx::Replay(i) = ctx.resolver
                    && let Some(at) = self
                        .modules
                        .as_ref()
                        .and_then(|m| m.replays.get(i))
                        .and_then(|r| r.import_span)
                {
                    diag = diag.note("this import loads the conflicting named module", at);
                }
                self.emit(diag.note(detail, span));
                return;
            }
            let state = self.modules.as_ref().and_then(|m| m.header_files_state.get(&key)).cloned();
            self.apply_header_macros(&defs, span.lo);
            if let Some((entered, once)) = state {
                self.import_entered.extend(entered);
                self.once_files.extend(once);
            }
            return;
        }
        if self.already_built(&key, span) {
            return;
        }

        let Ok(capsule) = self.read_header_capsule(&source, &ctx, span) else { return };
        if let Some(m) = self.modules.as_mut() {
            m.header_inputs.insert(
                key.clone(),
                HeaderInputs {
                    source: source.clone(),
                    context: ctx.clone(),
                    first_import: span,
                    builtin: None,
                    capsule: capsule.as_ref().map(|(artifact, _)| artifact.clone()),
                    macros: Rc::default(),
                    lookups: Rc::default(),
                },
            );
        }
        self.rec_hu = hu;
        if let Some((artifact, mut c)) = capsule {
            if c.sections.iter().any(|s| s.tag == bmi::SECTION_CONSTS)
                && !self.header_carry_inputs_match(&c, &source.identity, source.id, ctx.resolver)
            {
                c.sections.retain(|s| s.tag != bmi::SECTION_CONSTS);
            }
            self.record_header_capsule(ctx.resolver, &source.identity, &artifact.path);
            self.replay_capsule_unit(key, Some(source.id), artifact.path, c, span);
        } else {
            self.begin_unit(key, true, source.id, span, None);
        }
        self.rec_hu = u32::MAX;
    }

    /// Reads a supplied module file only if its primary text is the input
    /// selected for this import. The enclosing named capsule supplies
    /// recorded text; otherwise header search supplies live text.
    fn read_header_capsule(
        &mut self,
        source: &HeaderFile,
        ctx: &HeaderContext,
        span: Span,
    ) -> Result<Option<(HeaderArtifact, Capsule)>, ()> {
        let Some(path) = self.header_unit_file(&source.identity, ctx) else { return Ok(None) };
        let unit = &source.identity;
        self.callbacks.module_file_read(&ModuleFileRead {
            path: &path,
            module: unit,
            cache_inputs: None,
        });
        let read = bmi::read_file_with_digest(&self.sm.work_dir().join_str(&path));
        let metadata = read.as_ref().ok().map(|(_, size, digest)| (*size, *digest));
        let c = self.load_capsule(&path, read, Some(unit), span).ok_or(())?;
        if c.kind != UnitKind::HeaderUnit {
            let d = Diag::new(DiagId::pp_module_file_wrong_module, span)
                .arg(&path)
                .arg(&c.module)
                .arg(unit);
            self.emit(d);
            return Err(());
        }
        let Some(root) = c.files.first() else {
            self.emit(Diag::new(DiagId::pp_module_file_not_found, span).arg(path));
            return Err(());
        };
        let (size, digest) = metadata.expect("a validated capsule has a digest");
        let artifact =
            HeaderArtifact { path, size, digest, has_imports: !c.imports.is_empty(), replay: None };
        Ok((self.sm.text(source.id) == root.text).then_some((artifact, c)))
    }

    fn record_header_capsule(&mut self, ctx: Ctx, unit: &str, path: &str) {
        if ctx == Ctx::Main
            && let Some(rec) = self.modules.as_mut().and_then(|m| m.record.as_mut())
            && !rec.imports.iter().any(|(k, _)| k == unit)
        {
            rec.imports.push((unit.to_owned(), path.to_owned()));
        }
    }

    fn header_context(&self) -> HeaderContext {
        let ancestors = self.modules.as_ref().map_or_else(Vec::new, |m| {
            let mut replays: Vec<_> = m
                .building
                .iter()
                .zip(&m.unit_replay)
                .rev()
                .take_while(|(key, _)| key.starts_with('"'))
                .filter_map(|(_, &replay)| replay)
                .collect();
            replays.reverse();
            replays
        });
        HeaderContext { resolver: self.unit_ctx(), ancestors }
    }

    /// The path of a supplied or recorded header-unit module file. Never
    /// when scanning or preprocessing only, which build from source.
    fn header_unit_file(&self, identity: &str, ctx: &HeaderContext) -> Option<String> {
        let m = self.modules.as_ref()?;
        if m.opts.scan || m.opts.text {
            return None;
        }
        let given = m.opts.module_files.iter().rev().find(|(n, _)| n == identity);
        if let Some((_, p)) = given {
            return Some(p.display().to_string());
        }
        let named = match ctx.resolver {
            Ctx::Replay(i) => Some(i),
            _ => None,
        };
        ctx.ancestors.iter().rev().copied().chain(named).find_map(|i| {
            m.replays.get(i)?.imports.iter().find(|(n, _)| n == identity).map(|(_, p)| p.clone())
        })
    }

    /// True if `key` is built (nothing to do) or being built (a cycle,
    /// diagnosed).
    fn already_built(&mut self, key: &str, span: Span) -> bool {
        let Some(m) = &self.modules else { return true };
        if m.built.contains_key(key) {
            return true;
        }
        if let Some(i) = m.building.iter().position(|b| b == key) {
            let mut chain: Vec<&str> = m.building[i..].iter().map(String::as_str).collect();
            chain.push(key);
            let d = Diag::new(DiagId::pp_module_cycle, span).arg(key).arg(chain.join(" -> "));
            self.emit(d);
            return true;
        }
        false
    }

    /// Starts reading unit `key` from `file`: saves the importer's state,
    /// then pushes the file and the predefines over it. `replay` is the
    /// module file it is read from; the predefines are its own then, those
    /// of the importing unit for a header unit, and the main unit's
    /// otherwise.
    fn begin_unit(
        &mut self,
        key: String,
        header: bool,
        file: FileId,
        span: Span,
        replay: Option<usize>,
    ) {
        let ctx = self.unit_ctx();
        let Some(m) = &mut self.modules else { return };
        let builtin = match (replay, ctx) {
            (Some(i), _) => m.replays.get(i).and_then(|r| r.builtin),
            (None, Ctx::Replay(i)) if header => m.replays.get(i).and_then(|r| r.builtin),
            _ => m.builtin_file,
        };
        let (system, extern_c) = m.header_inputs.get_mut(&key).map_or((false, false), |inputs| {
            inputs.builtin = builtin;
            if let Some(capsule) = &mut inputs.capsule {
                capsule.replay = replay;
            }
            (inputs.source.system, inputs.source.extern_c)
        });
        let spelling = replay.filter(|_| header).and_then(|i| {
            let (name, _, _) = m.replays.get(i)?.files.first()?;
            Some(RecordedHeaderSpelling { name: name.clone(), gcc_name: None, lookup_index: None })
        });
        m.building.push(key.clone());
        m.unit_replay.push(replay);
        let module = m.module.take();
        // A header unit imported by a unit read from an imported module
        // file is found through that file's record too (a `.pcm` main
        // input's own files stay its inputs).
        let from_module_file = replay.is_some()
            || (header && matches!(ctx, Ctx::Replay(i) if m.main_replay != Some(i)));
        self.suspend_macro_history();
        let saved_scopes = self
            .record
            .as_deref_mut()
            .map_or_else(Vec::new, crate::record::PpRecord::save_active_scopes);
        let save = UnitSave {
            key: key.clone(),
            header,
            macros: std::mem::take(&mut self.macros),
            once_files: std::mem::take(&mut self.once_files),
            import_entered: std::mem::take(&mut self.import_entered),
            guards: std::mem::take(&mut self.guards),
            poisoned: std::mem::take(&mut self.poisoned),
            pushed: std::mem::take(&mut self.pushed),
            if_ndef: self.if_ndef.take(),
            include_depth: std::mem::replace(&mut self.include_depth, 0),
            first_hash: self.unit_first_hash.take(),
            pre_directive: std::mem::take(&mut self.unit_pre_directive),
            module,
            from_module_file,
            import_loc: span.lo,
            saved_scopes,
        };
        self.callbacks.module_unit(true, from_module_file);
        self.define_builtins();
        self.reconcile_macro_history();
        self.queue(Marker::UnitBegin { key, header, span, carried: None, image: None });
        self.push_file_as(file, Some(span.lo), None, None, (system, extern_c), spelling.as_ref());
        self.mark_macro_history_import();
        if let Some(Frame::File(f)) = self.frames.last_mut() {
            f.unit = Some(Box::new(save));
        }
        if header && self.rec_hu != u32::MAX {
            let hu = std::mem::replace(&mut self.rec_hu, u32::MAX);
            if replay.is_some() {
                self.rec_replayed(hu);
            } else {
                let (lookup, resolved_system) = self
                    .record
                    .as_deref()
                    .and_then(|r| r.incs().get(hu as usize))
                    .map_or((None, false), |x| (x.lookup, x.resolved_system));
                self.rec_entered(hu, file, lookup, resolved_system);
            }
        }
        if let Some(b) = builtin {
            self.push_file(b, None, None, None, false, false);
        }
    }

    /// The file of a unit ended: restores the importer's state and
    /// queues [`Marker::UnitEnd`].
    pub(crate) fn end_unit(
        &mut self,
        unit: FileId,
        save: Box<UnitSave>,
        image: Option<(Rc<bmi::ImageSection>, Span)>,
    ) {
        let save = *save;
        let exported: Vec<Arc<MacroDef>> = if save.header {
            let mut v: Vec<Arc<MacroDef>> = self
                .macros
                .map
                .values()
                .filter(|d| {
                    d.builtin.is_none()
                        && self
                            .sm
                            .offset_of(d.name_span.lo)
                            .is_some_and(|(f, _)| !self.is_builtin_file(f))
                })
                .cloned()
                .collect();
            v.sort_by_key(|d| d.name_span.lo);
            // spec/modules.md §11.13 "Header units": the export goes
            // through the record; a unit it cannot carry keeps its
            // in-process definitions.
            if self.modules.as_ref().is_some_and(|m| !m.opts.no_unit_record)
                && let Some(back) = self.unit_round_trip(unit, &v)
            {
                // The record saw each made (spec/pp.md "Preprocessing
                // record", stage 4): the exported copy keeps its key.
                if let Some(r) = self.record.as_deref_mut()
                    && r.is_full()
                {
                    for (b, d) in back.iter().zip(&v) {
                        if b.name == d.name {
                            r.alias(b, d);
                        }
                    }
                }
                v = back;
            }
            v
        } else {
            Vec::new()
        };
        // Header units carry their entered and `#pragma once`/`#import` files
        // to the importer (matching clang `HeaderSearch::ShouldEnterIncludeFile`,
        // WP-3863); named modules stay isolated for `#import`, while
        // `self.entered` (used by `was_entered` / `FrontEnd::consulted`) stays
        // monotonic across all entered files.
        let hu_state = if save.header {
            let entered: Vec<FileId> =
                self.import_entered.iter().copied().filter(|&f| !self.is_builtin_file(f)).collect();
            let once: Vec<FileId> =
                self.once_files.iter().copied().filter(|&f| !self.is_builtin_file(f)).collect();
            Some((entered, once))
        } else {
            None
        };
        self.macros = save.macros;
        self.once_files = save.once_files;
        self.import_entered = save.import_entered;
        self.guards = save.guards;
        self.poisoned = save.poisoned;
        self.pushed = save.pushed;
        self.if_ndef = save.if_ndef;
        self.include_depth = save.include_depth;
        self.unit_first_hash = save.first_hash;
        self.unit_pre_directive = save.pre_directive;
        if let Some(r) = self.record.as_deref_mut() {
            r.restore_active_scopes(save.saved_scopes);
        }
        if let Some((entered, once)) = &hu_state {
            self.import_entered.extend(entered.iter().copied());
            self.once_files.extend(once.iter().copied());
        }
        if let Some(m) = &mut self.modules {
            m.module = save.module;
            m.building.pop();
            m.unit_replay.pop();
            m.built.insert(save.key.clone(), exported.clone());
            if let Some(state) = hu_state {
                m.header_files_state.insert(save.key.clone(), state);
                if let Some(inputs) = m.header_inputs.get_mut(&save.key) {
                    Rc::get_mut(&mut inputs.macros)
                        .expect("active header inputs are unique")
                        .finish();
                }
            }
        }
        self.apply_header_macros(&exported, save.import_loc);
        self.reconcile_macro_history();
        self.callbacks.module_unit(false, save.from_module_file);
        self.queue(Marker::UnitEnd { key: save.key, image });
    }

    /// [cpp.import]/5: the macros of a header unit become visible.
    fn apply_header_macros(&mut self, defs: &[Arc<MacroDef>], at: Loc) {
        // Macros read from a module file or an image were not seen made.
        if let Some(r) = &self.record
            && r.is_full()
            && defs.iter().any(|d| !r.knows(d))
        {
            r.set_plain_flag(crate::record::RecordFlags::IMPORTED);
        }
        for d in defs {
            self.note_header_macro_write(d.name);
            self.record_macro_event(d.name, Some(d), at);
            if self.macro_history.is_some() {
                let cur_at =
                    self.cur_file_ref().map_or(Loc::INVALID, |f| f.base.with_offset(f.lx.offset()));
                self.record_macro_transition(d.name, Some(d), cur_at);
            }
            self.macros.map.insert(d.name, d.clone());
        }
        // Shadow tracking does not follow a header unit (spec/pp.md
        // "Shadow preprocessing").
        self.shadow_incomplete();
    }
}

/// The module of the header-unit module file built from the header at
/// `path`: `"` plus its canonical path (absolute when it cannot be
/// canonicalised), so every spelling that finds the same file finds it.
pub fn header_unit_key(path: &str) -> String {
    header_unit_key_in(path, &kiln_source::WorkDir::process())
}

/// [`header_unit_key`] of a `path` relative to `work_dir`.
pub fn header_unit_key_in(path: &str, work_dir: &kiln_source::WorkDir) -> String {
    let p = Path::new(path);
    let full = work_dir
        .canonicalize(p)
        .or_else(|_| work_dir.absolute(p))
        .unwrap_or_else(|_| p.to_path_buf());
    format!("\"{}", full.display())
}

fn include_key(includer: u32, req: &IncludeRequest) -> IncludeKey {
    IncludeKey {
        includer,
        name: req.name.clone(),
        angled: req.angled,
        kind: req.kind,
        lookup_from: req.lookup_from,
    }
}

fn embed_key(includer: u32, req: &EmbedRequest) -> EmbedKey {
    EmbedKey {
        includer,
        name: req.name.clone(),
        angled: req.angled,
        limit: req.limit,
        offset: req.offset,
        query_only: req.query_only,
    }
}

/// Moves the carried-constants section out of the kind-2 capsule `c`
/// read from `path` (spec/modules.md §11.11).
fn take_carried(path: &str, c: &mut Capsule) -> Option<Rc<bmi::CarriedSection>> {
    let i = c.sections.iter().position(|s| s.tag == bmi::SECTION_CONSTS)?;
    let s = c.sections.swap_remove(i);
    Some(Rc::new(bmi::CarriedSection { path: path.to_owned(), bytes: s.bytes }))
}
