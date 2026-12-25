//! C++20 modules, part A (spec/modules.md): the module preamble and unit
//! kinds ([module.unit], [module.global.frag], [module.private.frag],
//! [module.import]), export declarations ([module.interface]), and the
//! ownership / visibility rules ([module.context], [module.reach],
//! [basic.link]/8-11) consulted by name lookup, ADL and redeclaration
//! lookup. The data lives in [`kiln_ast::modules::ModuleTable`]; this
//! module keeps the per-unit parse state.

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind, FnStorage, VarStorage};
use kiln_ast::modules::{Owner, UnitInfo, UnitKind};
use kiln_ast::names::DeclName;
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use crate::Sema;

mod exposure;
mod header_unit;
mod same_text;
mod seen;
use crate::lookup::{Found, LookupKind};
use crate::scope::{Scope, ScopeKind};
pub use same_text::TextScope;

/// A module or import directive, as the preprocessor parsed it
/// (`kiln_pp::DirectiveKind`, converted by the parser).
#[derive(Clone, Copy, Debug)]
pub enum Directive<'s> {
    /// `module;`.
    GlobalFragment,
    /// `[export] module M[:P];`.
    Module {
        /// The dotted module name.
        name: &'s str,
        /// The partition.
        partition: Option<&'s str>,
        /// The `module` keyword's location (clang reports preamble
        /// errors there).
        kw_loc: Loc,
    },
    /// `module :private;`, with the `private` token's location.
    Private(Loc),
    /// `[export] import ...;`.
    Import {
        /// The unit key (spec/modules.md §3).
        key: &'s str,
        /// The name as written.
        display: &'s str,
    },
}

/// Where the current unit is in its preamble ([module.unit]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, kiln_snap::Snap)]
pub enum ModulePhase {
    /// Before any module directive.
    #[default]
    Start,
    /// In the global module fragment (`module;`).
    Gmf,
    /// In the module purview.
    Purview,
    /// In the private module fragment (`module :private;`).
    Private,
}

/// Ambient part of C++20 module state (stored inside `Sema::ambient`): the
/// active unit stack's `(unit, phase)` and the visible/same-module unit masks.
#[derive(Clone, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct ModuleAmbient {
    /// `(unit_index, phase)` for each open unit being read, innermost last.
    pub(crate) frames: Vec<(u16, ModulePhase)>,
    /// Per unit: visible (imported, directly or transitively) from the current unit.
    pub(crate) visible: Vec<bool>,
    /// Per unit: a unit of the current unit's named module.
    pub(crate) same: Vec<bool>,
}

impl ModuleAmbient {
    pub(crate) fn cur(&self) -> u16 {
        self.frames.last().map_or(0, |&(u, _)| u)
    }

    pub(crate) fn phase(&self) -> ModulePhase {
        self.frames.last().map_or(ModulePhase::Start, |&(_, p)| p)
    }

    /// Builds a portable, index-free snapshot of the current module region and
    /// visible imports (Rule A-digest).
    pub(crate) fn portable(&self, ast: &kiln_ast::Ast) -> ModuleAmbientSnapshot {
        let Some(&(cur_unit, phase)) = self.frames.last() else {
            return ModuleAmbientSnapshot::default();
        };
        let info = ast.modules.units.get(usize::from(cur_unit));
        let unit_kind = info.map_or(UnitKind::NonModule, |u| u.kind);
        let module = info.and_then(|u| u.module.clone());
        let partition = info.and_then(|u| u.partition.clone());
        let mut visible_imports: Vec<String> = self
            .visible
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| {
                if !v || i == usize::from(cur_unit) {
                    return None;
                }
                ast.modules.units.get(i).map(|u| u.key.clone())
            })
            .collect();
        visible_imports.sort();
        visible_imports.dedup();
        ModuleAmbientSnapshot { phase, unit_kind, module, partition, visible_imports }
    }
}

/// Portable snapshot of the active C++20 module region and visible imports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleAmbientSnapshot {
    /// Current module phase (`Start`, `Gmf`, `Purview`, `Private`).
    pub phase: ModulePhase,
    /// Kind of the current unit (`NonModule`, `Header`, `Interface`, ...).
    pub unit_kind: UnitKind,
    /// Named module of the current unit (if any).
    pub module: Option<String>,
    /// Partition of the current unit (if any).
    pub partition: Option<String>,
    /// Sorted keys of all other imported units currently visible.
    pub visible_imports: Vec<String>,
}

/// The per-unit parse state of one unit being read (preamble diagnostics, open
/// `export` declarations, and the enclosing unit's saved
/// `Sema::ambient().optimize_off` restored on `act_on_unit_end`).
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
struct Frame {
    /// The first token (`export` / `module`) of the module declaration.
    module_kw: Loc,
    /// The module declaration's `module` keyword.
    module_loc: Loc,
    /// The `private` of the private module fragment.
    private_loc: Loc,
    /// The first declaration of the unit (any phase).
    first_decl: Loc,
    /// A declaration was seen in the current purview / private fragment.
    decl_seen: bool,
    /// Open export declarations: (decl, `export` location).
    exports: Vec<(DeclId, Loc)>,
    /// Enclosing unit's `Sema::ambient().optimize_off`, restored on
    /// `act_on_unit_end` so an open `#pragma clang optimize off` in an
    /// imported module does not leak into the importer (WP-4111).
    saved_optimize_off: Option<Loc>,
}

/// Non-ambient module entity and diagnostic state of [`Sema`].
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct ModSema {
    /// The units being read, innermost last; `frames[0]` is the main file
    /// (kept in lockstep with `Sema::ambient().module_ambient.frames`).
    frames: Vec<Frame>,
    /// Unit index by key.
    keys: FxHashMap<String, u16>,
    /// The declarations already reported as exposures ([basic.link]/17;
    /// `exposure.rs`): one error each.
    exposed: kiln_source::fx::FxHashSet<DeclId>,
    /// Uses of TU-local entities waiting for the end of their
    /// full-expression or declaration (`exposure.rs`).
    pending_exposures: Vec<exposure::PendingExposure>,
    /// Per instantiated function of a template of this unit's purview
    /// (its first declaration): the first TU-local entity its body
    /// names ([basic.link]/16.5; `exposure.rs`, WP-1814).
    inst_tu_local: FxHashMap<DeclId, DeclId>,
    /// Per instantiated inline function of a template of this unit's
    /// purview: the instantiations of such templates its body names.
    inst_spec_uses: FxHashMap<DeclId, Vec<DeclId>>,
    /// Per instantiated function of a template of this unit's purview that
    /// is not inline (its first declaration): the first TU-local entity
    /// named in the declarations of a local class or closure type its
    /// deduced return type names, which makes it TU-local
    /// ([basic.link]/15.5; `exposure.rs`, WP-1846).
    escaped_tu_local: FxHashMap<DeclId, DeclId>,
    /// Uses of an instantiation in a part [basic.link]/15 considers,
    /// decided at the end of the unit, with whether a TU-local one is
    /// clang 22's warning (an inline variable's initializer) rather than
    /// an exposure.
    deferred_exposures: Vec<(exposure::PendingExposure, bool)>,
    /// Declarations whose type names a local class or closure type of an
    /// instantiated function of this unit's purview: `(owner, at, class,
    /// function)`, an exposure if that function is TU-local, decided at
    /// the end of the unit (`exposure.rs`, WP-1856).
    deferred_local_types: Vec<(DeclId, Loc, DeclId, DeclId)>,
    /// Held uses in the local classes and closure types of a non-inline
    /// function's body, decided at its end by its deduced return type
    /// (`exposure.rs`, WP-1820).
    escapes: Vec<exposure::PendingExposure>,
    /// The TU-local functions in an overload set named outside any
    /// declaration a use is held for (a default argument; WP-1819), at the
    /// id-expression.
    set_uses: Vec<(Loc, DeclId)>,
    /// Uses of TU-local entities in the decl-specifiers and declarators of
    /// the declarations being parsed, by deprecation delay level
    /// (`exposure.rs`, WP-1821).
    decl_uses: Vec<(usize, DeclId, Loc)>,
    /// Instantiated functions whose uses get clang 22's warning though they
    /// are not TU-local (WP-1821).
    inst_warn: kiln_source::fx::FxHashSet<DeclId>,
    /// The first token of the qualified name whose reference is being
    /// built, while it is (where clang 22 warns for a TU-local
    /// enumerator).
    pub(crate) qualified_use_begin: Option<Loc>,
    /// The `{` of each unnamed namespace opened while modules are active
    /// (clang reports unnamed-namespace export errors there).
    anon_braces: FxHashMap<DeclId, Loc>,
    /// Set while a failed lookup is redone ignoring visibility, to
    /// diagnose a missing import ([`Sema::module_hidden_lookup`]).
    see_hidden: std::cell::Cell<bool>,
    /// The main-file offset just past the main unit's last module or
    /// import directive, and whether one of them left no offset (the
    /// declaration image's preamble, spec/modules.md §11.11 "Imports,
    /// partitions and using-declarations").
    preamble: (Option<u32>, bool),
    /// The deduplication keys (spec/modules.md §6) of a snapshot prefix's
    /// namespace-scope declarations, which its producer parsed without
    /// module tracking: a consumer that activates modules records them
    /// as its own unit's, as a replay of the prefix would have
    /// ([`Sema::take_prefix_keys`], WP-1395).
    prefix_keys: Vec<PrefixKey>,
    /// [`Self::prefix_keys`] are being recorded (a snapshot producer's
    /// prefix; off again at its end).
    recording_prefix_keys: bool,
    /// Where the declaration being parsed starts, if it has other tokens
    /// than another unit's at the same place
    /// ([`Sema::module_text_differs`]).
    text_differs: Option<Loc>,
    /// The declarations of another unit that the one being parsed writes
    /// again, with the same tokens ([`Sema::module_text_again`]).
    text_again: Option<(DeclId, DeclId)>,
    /// The declarations at namespace scope by name
    /// ([`Sema::module_names_seen`]); listed again when first asked for.
    #[snap(skip)]
    named: seen::NamedDecls,
    /// The last class or enumeration whose definition was merged: what was
    /// declared for it, and the other unit's definition
    /// ([`Sema::module_merged_tag`]).
    pub(crate) merged_tag: Option<(DeclId, DeclId)>,
    /// The using-directives of a namespace (primary) seen while modules are
    /// active, with the namespace each nominates
    /// ([`Sema::module_note_directive`]).
    directives: FxHashMap<DeclId, Vec<(DeclId, DeclId)>>,
}

/// One namespace-scope declaration of a snapshot prefix: its first and
/// last tokens, its token count and the declarations it made (`lo..hi`,
/// [`DeclId`] indices).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct PrefixKey {
    pub start: Loc,
    pub end: Loc,
    pub ntoks: u32,
    pub lo: u32,
    pub hi: u32,
    /// No other key is of a part of it.
    pub leaf: bool,
    /// The hash of its tokens.
    pub text: u64,
    /// The hash of what its names mean ([`Sema::module_names_seen`]).
    pub seen: u64,
    pub scope: TextScope,
}

/// What a declaration is attached to ([module.unit]/7), for a message.
fn module_shown(m: Option<&str>) -> String {
    m.map_or_else(|| "the global module".to_owned(), |m| format!("module {m}"))
}

/// True for a function or variable declared `static` at namespace scope, a
/// non-inline `const` variable there, or any declaration in an unnamed
/// namespace ([basic.link]/3).
fn internal(s: &Sema<'_, '_>, d: DeclId) -> bool {
    internal_storage(s, d) || internal_const(s, d)
}

/// `const int n = 1;`, in no unnamed namespace (not the pattern of a
/// variable template, which has no linkage of its own). Not in a purview,
/// inside `extern "C++"` neither ([basic.link]/3.2), nor directly in a
/// linkage specification without braces, which is as `extern` ([dcl.link]/8).
fn internal_const(s: &Sema<'_, '_>, d: DeclId) -> bool {
    let ast = &s.ast;
    let first = ast.first(d);
    ast.decls.get(first).kind() == DeclKind::Var
        && !internal_storage(s, first)
        && !ast.modules.owner(first).purview
        && !ast.decls.is_single_line_linkage(first)
        && ast.described_template(first).is_none()
        && ast.formal_linkage(first) == kiln_ast::linkage::Linkage::Internal
}

/// `static`, or in an unnamed namespace.
fn internal_storage(s: &Sema<'_, '_>, d: DeclId) -> bool {
    let ast = &s.ast;
    // A structured binding, or a member of an anonymous union, is declared
    // as its variable is.
    let d = ast.decls.binding_decomp(d).unwrap_or_else(|| match ast.decls.get(d).kind() {
        DeclKind::IndirectField => ast.lists.iter(ast.indirect_field_chain(d)).next().unwrap_or(d),
        _ => d,
    });
    let first = ast.first(d);
    let n = ast.decls.get(first);
    let by_storage = match n.kind() {
        DeclKind::Function => {
            ast.decls.function(first).is_some_and(|f| f.spec.storage() == FnStorage::Static)
        }
        DeclKind::Var => {
            ast.decls.var(first).is_some_and(|v| v.spec.storage() == VarStorage::Static)
        }
        DeclKind::FunctionTemplate | DeclKind::VarTemplate => {
            return ast
                .template_info(first)
                .and_then(|t| t.pattern)
                .is_some_and(|t| internal(s, t));
        }
        _ => false,
    };
    by_storage || anon_ns_of(s, first).is_some()
}

/// The innermost unnamed namespace enclosing `d`.
fn anon_ns_of(s: &Sema<'_, '_>, d: DeclId) -> Option<DeclId> {
    let mut c = s.ast.decls.get(d).ctx();
    while let Some(x) = c {
        let n = s.ast.decls.get(x);
        if n.kind() == DeclKind::Namespace && n.name() == DeclName::EMPTY {
            return Some(x);
        }
        c = n.ctx();
    }
    None
}

impl Sema<'_, '_> {
    // -- activation and units ---------------------------------------------------

    /// Starts tracking module ownership (the main file may hold module
    /// directives, or one was reached). Idempotent.
    pub fn module_activate(&mut self) {
        if self.modules.frames.is_empty() {
            self.ast.modules.active = true;
            if self.ast.modules.units.is_empty() {
                self.ast.modules.units.push(UnitInfo::default());
            }
            self.modules.frames.push(Frame::default());
            self.ambient_mut().module_ambient.frames.push((0, ModulePhase::Start));
            self.module_recompute();
        }
    }

    /// A snapshot producer's prefix starts: its namespace-scope
    /// declarations are noted ([`Self::note_prefix_key`]) until
    /// [`Self::end_prefix_keys`].
    pub fn record_prefix_keys(&mut self) {
        self.modules.recording_prefix_keys = true;
    }

    /// Whether the parser should note its namespace-scope declarations
    /// ([`Self::note_prefix_key`]).
    #[must_use]
    pub fn records_prefix_keys(&self) -> bool {
        self.modules.recording_prefix_keys
    }

    /// Notes a namespace-scope declaration of a snapshot prefix.
    pub fn note_prefix_key(&mut self, k: PrefixKey) {
        if self.modules.recording_prefix_keys {
            self.modules.prefix_keys.push(k);
        }
    }

    /// How many were noted.
    #[must_use]
    pub fn prefix_key_count(&self) -> usize {
        self.modules.prefix_keys.len()
    }

    /// The prefix ends: nothing more is noted.
    pub fn end_prefix_keys(&mut self) {
        self.modules.recording_prefix_keys = false;
    }

    /// The keys of a restored snapshot's prefix, once, for the parser's
    /// deduplication records when it activates modules.
    pub fn take_prefix_keys(&mut self) -> Vec<PrefixKey> {
        std::mem::take(&mut self.modules.prefix_keys)
    }

    /// The unit the declarations made now belong to (0: the main file).
    pub(crate) fn module_cur_unit(&self) -> u16 {
        self.ambient().module_ambient.cur()
    }

    /// True while modules are tracked.
    pub fn modules_active(&self) -> bool {
        self.ast.modules.active
    }

    /// Whether `d` belongs to a named module unit for lambda mangling
    /// numbering (clang 20+; WP-4117): either the unit currently being
    /// parsed is a named module unit (its global module fragment, purview,
    /// or private module fragment), or `d` (or the template pattern it was
    /// instantiated from) is owned by a named module's purview.
    pub(crate) fn decl_in_named_module_for_lambda(&self, d: DeclId) -> bool {
        if self.clang_compat < 20 {
            return false;
        }
        if self.ambient().module_ambient.phase() != ModulePhase::Start {
            return true;
        }
        if !self.ast.modules.active {
            return false;
        }
        let first = self.ast.first(d);
        let origin = self.ast.instantiated_from(first).map_or(first, |p| self.ast.first(p));
        self.ast.modules.purview_module(origin).is_some()
    }

    /// The tokens of the imported unit `key` start (spec/modules.md §3).
    pub fn act_on_unit_begin(&mut self, key: &str, header: bool) {
        self.module_activate();
        let idx = u16::try_from(self.ast.modules.units.len()).unwrap_or(u16::MAX);
        let kind = if header { UnitKind::Header } else { UnitKind::NonModule };
        self.ast.modules.units.push(UnitInfo { key: key.to_owned(), kind, ..UnitInfo::default() });
        self.modules.keys.insert(key.to_owned(), idx);
        let saved_optimize_off = self.ambient_mut().optimize_off.take();
        self.modules.frames.push(Frame { saved_optimize_off, ..Frame::default() });
        self.ambient_mut().module_ambient.frames.push((idx, ModulePhase::Start));
        self.module_owner_changed();
        self.module_recompute();
    }

    /// The tokens of the imported unit `key` ended.
    pub fn act_on_unit_end(&mut self, _key: &str) {
        if self.modules.frames.len() > 1
            && let Some(popped) = self.modules.frames.pop()
        {
            self.ambient_mut().optimize_off = popped.saved_optimize_off;
            self.ambient_mut().module_ambient.frames.pop();
        }
        self.module_owner_changed();
        self.module_recompute();
        let mut memo = self.classify_memo.borrow_mut();
        memo.spec_lookahead.clear();
        memo.pattern_members.by_template.clear();
        memo.template_spec_members.by_template.clear();
    }

    /// The owner of the declarations made from now on.
    fn module_owner(&self) -> Owner {
        let Some(f) = self.modules.frames.last() else { return Owner::default() };
        let &(unit, phase) =
            self.ambient().module_ambient.frames.last().unwrap_or(&(0, ModulePhase::Start));
        let purview = matches!(phase, ModulePhase::Purview | ModulePhase::Private);
        Owner { unit, purview, exported: purview && !f.exports.is_empty() }
    }

    /// Whether a declaration made now in lexical context `lexical` is
    /// attached to a named module ([module.unit]/7): in a purview and in
    /// no linkage specification.
    pub(crate) fn attaches_to_named_module(&self, lexical: DeclId) -> bool {
        if !self.module_owner().purview {
            return false;
        }
        let mut c = Some(lexical);
        while let Some(x) = c {
            match self.ast.decls.get(x).kind() {
                DeclKind::LinkageSpec => return false,
                DeclKind::Export => c = self.ast.decls.get(x).ctx(),
                _ => return true,
            }
        }
        true
    }

    pub(crate) fn module_owner_changed(&mut self) {
        let o = self.module_owner();
        let next = self.ast.decls.next_id();
        self.ast.modules.set_owner_from(next, o);
    }

    /// Recomputes the units visible from the current one: its imports,
    /// transitively through `export import` ([module.import]/7), and all
    /// imports of the units of its own named module ([module.import]/8).
    fn module_recompute(&mut self) {
        let units = &self.ast.modules.units;
        let n = units.len();
        let cur = usize::from(self.ambient().module_ambient.cur());
        let cur_mod =
            units.get(cur).filter(|u| u.kind.is_named()).and_then(|u| u.module.as_deref());
        let same: Vec<bool> = units
            .iter()
            .map(|u| u.kind.is_named() && cur_mod.is_some() && u.module.as_deref() == cur_mod)
            .collect();
        let mut vis = vec![false; n];
        if let Some(v) = vis.get_mut(cur) {
            *v = true;
        }
        let mut stack = vec![cur];
        while let Some(u) = stack.pop() {
            let Some(info) = units.get(u) else { continue };
            for (key, exported) in &info.imports {
                if u != cur && !exported && !same[u] {
                    continue;
                }
                let Some(&v) = self.modules.keys.get(key) else { continue };
                let v = usize::from(v);
                if v < n && !vis[v] {
                    vis[v] = true;
                    stack.push(v);
                }
            }
        }
        let ma = &mut self.ambient_mut().module_ambient;
        ma.visible = vis;
        ma.same = same;
    }

    // -- directives ----------------------------------------------------------------

    /// A module or import directive ([cpp.module], [cpp.import]) reached
    /// at the start of a namespace-scope declaration.
    /// `loc` is the directive's first token, `export` whether it starts
    /// with `export`.
    #[allow(clippy::too_many_lines)]
    pub fn act_on_module_directive(&mut self, loc: Loc, export: bool, d: Directive<'_>) {
        self.module_activate();
        let cur = usize::from(self.ambient().module_ambient.cur());
        let phase = self.ambient().module_ambient.phase();
        let Some(f) = self.modules.frames.last().cloned() else { return };
        match d {
            Directive::GlobalFragment => {
                if phase != ModulePhase::Start || f.first_decl.is_valid() {
                    let m = self.diag(DiagId::sema_module_gmf_not_first, loc);
                    self.emit(m);
                    return;
                }
                if let Some(af) = self.ambient_mut().module_ambient.frames.last_mut() {
                    af.1 = ModulePhase::Gmf;
                }
            }
            Directive::Module { name, partition, kw_loc } => {
                if f.module_loc.is_valid() {
                    let note = self.diag(DiagId::note_module_previous_decl, f.module_loc);
                    let m = self.diag(DiagId::sema_module_multiple_decls, kw_loc);
                    self.emit(m.with_note(note));
                    return;
                }
                if phase == ModulePhase::Start && f.first_decl.is_valid() {
                    let note = self.diag(DiagId::note_module_add_gmf, f.first_decl);
                    let m = self.diag(DiagId::sema_module_decl_not_first, kw_loc);
                    self.emit(m.with_note(note));
                }
                let kind = match (export, partition.is_some()) {
                    (true, false) => UnitKind::Interface,
                    (false, false) => UnitKind::Implementation,
                    (true, true) => UnitKind::PartitionInterface,
                    (false, true) => UnitKind::PartitionImplementation,
                };
                if let Some(u) = self.ast.modules.units.get_mut(cur) {
                    u.kind = kind;
                    u.module = Some(name.to_owned());
                    u.partition = partition.map(str::to_owned);
                    // [module.unit]/8: an implementation unit imports its
                    // primary interface.
                    if kind == UnitKind::Implementation {
                        u.imports.push((name.to_owned(), false));
                    }
                }
                if let Some(af) = self.ambient_mut().module_ambient.frames.last_mut() {
                    af.1 = ModulePhase::Purview;
                }
                if let Some(f) = self.modules.frames.last_mut() {
                    f.module_kw = loc;
                    f.module_loc = kw_loc;
                    f.decl_seen = false;
                }
                self.module_owner_changed();
                self.module_recompute();
            }
            Directive::Private(ploc) => {
                let kind = self.ast.modules.units.get(cur).map_or(UnitKind::NonModule, |u| u.kind);
                if !f.module_loc.is_valid() {
                    let m = self.diag(DiagId::sema_module_private_no_module, ploc);
                    self.emit(m);
                } else if !kind.is_interface() {
                    let m = self.diag(DiagId::sema_module_private_in_impl, ploc);
                    self.emit(m);
                } else if phase == ModulePhase::Private {
                    let note = self.diag(DiagId::note_previous_definition, f.private_loc);
                    let m = self.diag(DiagId::sema_module_private_redefined, ploc);
                    self.emit(m.with_note(note));
                } else {
                    if let Some(af) = self.ambient_mut().module_ambient.frames.last_mut() {
                        af.1 = ModulePhase::Private;
                    }
                    if let Some(f) = self.modules.frames.last_mut() {
                        f.private_loc = loc;
                        f.decl_seen = false;
                    }
                    self.module_owner_changed();
                }
            }
            Directive::Import { key, display } => {
                if self.ctx != self.ast.tu {
                    let within = self.decl_name_str(self.ast.decls.get(self.ctx).name());
                    let m = self
                        .diag(DiagId::sema_module_import_not_file_scope, loc)
                        .arg(display)
                        .arg(format!("namespace '{within}'"));
                    self.emit(m);
                }
                if key.starts_with(':') {
                    let m = self.diag(DiagId::sema_module_partition_import_outside, loc);
                    self.emit(m);
                    return;
                }
                if matches!(phase, ModulePhase::Purview | ModulePhase::Private) && f.decl_seen {
                    let m = self.diag(DiagId::sema_module_import_not_first, loc);
                    self.emit(m);
                } else if export
                    && !(phase == ModulePhase::Purview && self.module_unit_is_interface())
                    && !self.in_header_unit()
                {
                    let m = self.diag(DiagId::sema_module_export_not_interface, loc);
                    self.emit(m);
                }
                if let Some(u) = self.ast.modules.units.get_mut(cur) {
                    u.imports.push((key.to_owned(), export));
                }
                self.module_recompute();
            }
        }
    }

    /// [basic.link]/15.2, /17: the definition of constexpr variable `v`,
    /// not TU-local, in the purview of a module interface unit or module
    /// partition (not its private module fragment), whose value `cv` is
    /// TU-local, is an exposure, and the program is ill-formed (GCC 16.1;
    /// clang 22 accepts; WP-1669). A value is TU-local when it is, or
    /// points to, a function or variable with internal linkage, or is an
    /// object with such a subobject ([basic.link]/16). Only that rule is
    /// checked here; a declaration that names a TU-local entity is
    /// `exposure.rs`'s (spec/modules.md §5 "Exposures").
    pub(crate) fn module_check_constexpr_exposure(
        &mut self,
        v: DeclId,
        cv: kiln_ast::ids::ConstValueId,
    ) {
        if !self.module_exposure_purview()
            || !self.has_external_linkage(v)
            || self.modules.exposed.contains(&v)
        {
            return;
        }
        let Some(e) = self.tu_local_referent(cv) else { return };
        self.modules.exposed.insert(v);
        let (name, what) = (self.decl_name(v), self.decl_name(e));
        let msg = self
            .diag(DiagId::sema_constexpr_var_tu_local_value, self.ast.decls.get(v).loc())
            .arg(name)
            .arg(what);
        self.emit(msg);
    }

    /// The internal-linkage function or variable constant value `cv`
    /// points to, itself or through a subobject.
    pub(super) fn tu_local_referent(&self, cv: kiln_ast::ids::ConstValueId) -> Option<DeclId> {
        use kiln_ast::consts::{ConstValue, PtrBase, Scalar};
        let mut work = vec![cv];
        let mut seen = kiln_source::fx::FxHashSet::default();
        while let Some(c) = work.pop() {
            if !seen.insert(c) {
                continue;
            }
            match self.ast.consts.get(c) {
                ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                    PtrBase::Decl(d) | PtrBase::Function(d) if self.has_internal_linkage(d) => {
                        return Some(d);
                    }
                    PtrBase::Const(c) => work.push(c),
                    _ => {}
                },
                ConstValue::Scalar(Scalar::MemberPtr { member, .. })
                    if self.has_internal_linkage(member) =>
                {
                    return Some(member);
                }
                ConstValue::Aggregate(img) => work.extend(img.relocs.iter().map(|r| r.value)),
                ConstValue::Scalar(_) => {}
            }
        }
        None
    }

    fn module_unit_is_interface(&self) -> bool {
        let cur = usize::from(self.ambient().module_ambient.cur());
        self.ast.modules.units.get(cur).is_some_and(|u| u.kind.is_interface())
    }

    /// A preprocessing directive that may not precede a module directive
    /// ([cpp.pre]/1; P3868R1 allows only `#line` and the like) preceded
    /// the unit's `module;` or module declaration; `loc` is the unit's
    /// first directive. clang 22 then treats it as the first declaration,
    /// rejecting the directive (clang 19 accepts).
    pub fn module_note_pp_directive(&mut self, loc: Loc) {
        if self.clang_compat < 22 {
            return;
        }
        self.module_activate();
        if self.ambient().module_ambient.phase() == ModulePhase::Start
            && let Some(f) = self.modules.frames.last_mut()
            && !f.first_decl.is_valid()
        {
            f.first_decl = loc;
        }
    }

    /// A namespace-scope declaration starts at `loc` (for the import
    /// ordering rule of [module.import]/1).
    pub fn module_note_decl(&mut self, loc: Loc) {
        if let Some(f) = self.modules.frames.last_mut() {
            if !f.first_decl.is_valid() {
                f.first_decl = loc;
            }
            f.decl_seen = true;
        }
    }

    // -- export declarations ---------------------------------------------------

    /// `export` declaration / `export { ... }` ([module.interface]/1):
    /// opens the transparent export context.
    pub fn act_on_start_export(&mut self, loc: Loc) -> DeclId {
        self.module_activate();
        let phase = self.ambient().module_ambient.phase();
        let f = self.modules.frames.last().cloned().unwrap_or_default();
        if let Some(&(_, outer)) = f.exports.last() {
            let note = self.diag(DiagId::note_module_export_block_begins, outer);
            let m = self.diag(DiagId::sema_module_export_nested, loc);
            self.emit(m.with_note(note));
        } else if phase == ModulePhase::Private {
            let note = self.diag(DiagId::note_module_private_begins, f.private_loc);
            let m = self.diag(DiagId::sema_module_export_in_private, loc);
            self.emit(m.with_note(note));
        } else if phase != ModulePhase::Purview || !self.module_unit_is_interface() {
            let mut m = self.diag(DiagId::sema_module_export_not_interface, loc);
            if phase == ModulePhase::Purview {
                m = m.with_note(self.diag(DiagId::note_module_add_export, f.module_kw));
            }
            self.emit(m);
        } else if let Some(ns) = self.module_enclosing_anon_ns() {
            let note = self.diag(DiagId::note_module_anon_ns_begins, self.module_anon_loc(ns));
            let m = self.diag(DiagId::sema_module_export_in_anon_ns, loc);
            self.emit(m.with_note(note));
        }
        let ctx = self.ctx;
        let e = self.builder().export_decl(ctx, loc);
        self.scopes.push(Scope::new(ScopeKind::LinkageSpec, Some(e)));
        self.ctx = e;
        self.open_lexical_block(e);
        if let Some(f) = self.modules.frames.last_mut() {
            f.exports.push((e, loc));
        }
        self.module_owner_changed();
        e
    }

    /// Records the `{` of the unnamed namespace `ns`.
    pub fn module_note_anon_namespace(&mut self, ns: DeclId, lbrace: Loc) {
        self.modules.anon_braces.insert(ns, lbrace);
    }

    /// Where unnamed namespace `ns` is reported: its `{` if known.
    fn module_anon_loc(&self, ns: DeclId) -> Loc {
        self.modules.anon_braces.get(&ns).copied().unwrap_or_else(|| self.ast.decls.get(ns).loc())
    }

    /// The end of the export declaration `e`: checks what it exported
    /// ([module.interface]/3, /2). `block` is true for `export { ... }`
    /// (clang adds the "export block begins here" note only then).
    pub fn act_on_finish_export(&mut self, e: DeclId, block: bool) {
        self.close_lexical_block();
        self.scopes.pop();
        self.ctx = self.ast.decls.get(e).ctx().unwrap_or(self.ast.tu);
        let mut loc = self.ast.decls.get(e).loc();
        if let Some(f) = self.modules.frames.last_mut()
            && let Some((_, l)) = f.exports.pop()
        {
            loc = l;
        }
        self.module_owner_changed();
        self.module_check_exported(e, block.then_some(loc));
    }

    /// True if the current context is an export declaration, seen
    /// through linkage specifications only (clang's `CurContext` in
    /// `diagnoseQualifiedDeclaration`): `export void S::f() {}` and
    /// `export extern "C++" { void S::f() {} }`, not `export namespace N {
    /// void S::f() {} }`.
    pub(crate) fn module_in_export_decl(&self) -> bool {
        let mut c = self.ctx;
        for _ in 0..10_000 {
            match self.kind_of(c) {
                DeclKind::Export => return true,
                DeclKind::LinkageSpec => match self.ast.decls.get(c).ctx() {
                    Some(p) => c = p,
                    None => return false,
                },
                _ => return false,
            }
        }
        false
    }

    /// [module.interface]/1, /6: an export-declaration declares namespace
    /// members only, so a qualified redeclaration of a member of the
    /// class (or enumeration) `dc` directly in one is diagnosed at the
    /// declarator-id `loc` (clang's `err_export_non_namespace_scope_name`).
    /// The declaration is still declared as written (clang drops a member
    /// function or variable, then diagnoses uses of the class's members
    /// in its body; kiln does not cascade). True if diagnosed.
    pub(crate) fn module_check_export_member(&mut self, dc: DeclId, name: &str, loc: Loc) -> bool {
        if matches!(self.kind_of(dc), DeclKind::Namespace | DeclKind::TranslationUnit)
            || !self.module_in_export_decl()
        {
            return false;
        }
        let m = self.diag(DiagId::sema_module_export_non_namespace_scope_name, loc).arg(name);
        self.emit(m);
        true
    }

    /// The innermost unnamed namespace the current context is in.
    fn module_enclosing_anon_ns(&self) -> Option<DeclId> {
        let n = self.ast.decls.get(self.ctx);
        if n.kind() == DeclKind::Namespace && n.name() == DeclName::EMPTY {
            return Some(self.ctx);
        }
        anon_ns_of(self, self.ctx)
    }

    /// [module.interface]/3 (C++20 wording, as clang 22): an exported
    /// declaration shall not have internal linkage; [module.interface]/2:
    /// no unnamed namespace is exported.
    fn module_check_exported(&mut self, e: DeclId, block_loc: Option<Loc>) {
        let lo = e.index() + 1;
        let hi = self.ast.decls.next_id().index();
        for i in lo..hi {
            let d = DeclId::new(i);
            let n = self.ast.decls.get(d);
            // Using-declarations are checked through their (implicit) shadows.
            let implicit = n.has(DeclFlags::IMPLICIT) && n.kind() != DeclKind::UsingShadow;
            if implicit || !self.exported_by(d, e) {
                continue;
            }
            match n.kind() {
                DeclKind::Namespace if n.name() == DeclName::EMPTY => {
                    let m = self.diag(DiagId::sema_module_export_anon_ns, self.module_anon_loc(d));
                    self.emit(m);
                }
                DeclKind::UsingShadow => {
                    let t = self.ast.strip_shadow(d);
                    let mt = &self.ast.modules;
                    // Module linkage: owned by a named module's purview and
                    // never exported.
                    let module_linkage = || {
                        let o = mt.owner(t);
                        o.purview && !o.exported && !self.ast.entity_is_exported(t)
                    };
                    let linkage = if t == d {
                        None
                    } else if internal(self, t) {
                        Some(0u8)
                    } else if module_linkage() {
                        Some(1)
                    } else {
                        None
                    };
                    if let Some(k) = linkage {
                        let note = self
                            .diag(DiagId::note_module_using_target, self.ast.decls.get(t).loc());
                        let name = self.decl_name_str(self.ast.decls.get(t).name());
                        let m = self
                            .diag(DiagId::sema_module_export_using_internal, n.loc())
                            .arg(name)
                            .arg(k);
                        self.emit(m.with_note(note));
                    }
                }
                DeclKind::Function
                | DeclKind::Var
                | DeclKind::FunctionTemplate
                | DeclKind::VarTemplate
                    if internal(self, d) && anon_ns_of(self, d).is_none() =>
                {
                    let name = self.decl_name_str(n.name());
                    let mut m = self.diag(DiagId::sema_module_export_internal, n.loc()).arg(name);
                    if let Some(l) = block_loc {
                        m = m.with_note(self.diag(DiagId::note_module_export_block_begins, l));
                    }
                    self.emit(m);
                }
                _ => {}
            }
        }
    }

    /// True if `d` is directly in export `e`, possibly through namespaces
    /// and linkage specifications.
    fn exported_by(&self, d: DeclId, e: DeclId) -> bool {
        // A namespace through its lexical context: a reopened namespace's
        // semantic context is its first declaration's (an unnamed
        // namespace reopened inside `export`). Anything else through its
        // semantic one (an out-of-line member is in its class).
        let n = self.ast.decls.get(d);
        let mut c =
            if n.kind() == DeclKind::Namespace { self.ast.decls.lexical_ctx(d) } else { n.ctx() };
        while let Some(x) = c {
            if x == e {
                return true;
            }
            match self.ast.decls.get(x).kind() {
                DeclKind::Namespace | DeclKind::LinkageSpec => c = self.ast.decls.lexical_ctx(x),
                _ => return false,
            }
        }
        false
    }

    // -- visibility --------------------------------------------------------------

    /// The namespace-scope declaration whose owner decides whether `raw`
    /// is visible: `raw` itself, or the enumeration of an unscoped
    /// enumerator; `None` for anything not at namespace scope (a scoped
    /// enumerator included), and namespaces. A using-declaration's shadow
    /// is implicit but has the using-declaration's owner: a shadow of a
    /// non-exported using-declaration is not visible to an importer even
    /// when its target is ([module.interface]/7, [namespace.udecl]/1).
    /// Only a purview shadow is filtered: a global-module shadow (a
    /// header's `using ::size_t;`) stays judged by its target, as before
    /// S6, since a later unit's own `#include` of a guarded header does
    /// not redeclare it.
    fn module_scope_decl(&self, raw: DeclId) -> Option<DeclId> {
        self.ast.module_scope_decl(raw)
    }

    /// True if `raw` (a lookup result before looking through using
    /// shadows) is visible from the current unit (spec/modules.md §5).
    pub(crate) fn module_visible(&self, raw: DeclId) -> bool {
        let mt = &self.ast.modules;
        if !mt.active || !self.inst.stack.is_empty() || self.modules.see_hidden.get() {
            return true;
        }
        let Some(d) = self.module_scope_decl(raw) else { return true };
        self.module_visible_owner(d, mt.owner(d))
    }

    /// `raw` when it is visible, else a visible redeclaration of its
    /// entity (clang `LookupResult::getAcceptableDecl` /
    /// `findAcceptableDecl`): a lookup table holds only the latest
    /// declaration, which may belong to a unit the current one does not
    /// see while an earlier redeclaration is its own or merged into it
    /// (the global module is one module: [module.global.frag]/1,
    /// spec/modules.md §6). `None` when no declaration is visible.
    pub(crate) fn module_visible_redecl(&self, raw: DeclId) -> Option<DeclId> {
        if self.module_header_twin(raw) {
            return None;
        }
        self.ast.module_visible_redecl_with(raw, |d| self.module_visible(d))
    }

    /// [`Sema::module_visible_redecl`] for a declaration found in namespace
    /// (or translation unit) `ns`: also treats an unscoped enumerator as
    /// visible when `ns` holds a visible `UsingShadow` targeting its
    /// enumeration (`export using ::En;`, WP-4300).
    /// An internal declaration of a header unit gives way to the current
    /// unit's own for the same name ([`Self::module_header_twin`]).
    pub(crate) fn module_visible_redecl_in(&self, ns: DeclId, raw: DeclId) -> Option<DeclId> {
        self.module_visible_redecl(raw).or_else(|| {
            self.ast
                .is_exported_unscoped_enumerator_in_edges(&self.ast, ns, raw, &mut |d| {
                    self.module_visible_redecl(d)
                })
                .then_some(raw)
        })
    }

    /// Whether the header unit's declaration `raw` in `ns` has internal
    /// linkage and the current unit declares one of its kind and name (for
    /// a function: and type) there, before the import or by writing its text
    /// again now: two entities.
    fn module_header_twin(&self, raw: DeclId) -> bool {
        let mt = &self.ast.modules;
        let (unit, cur) = (mt.owner(raw).unit, self.module_current_unit());
        if unit == cur || !self.module_is_header(unit) || !internal(self, raw) {
            return false;
        }
        if self.text_again(raw) {
            return true;
        }
        let key = |d: DeclId| {
            let n = self.ast.decls.get(d);
            (n.kind(), n.kind().is_function().then(|| n.ty().map(|t| self.ast.types.canonical(t))))
        };
        let Some(ns) = self.ast.decls.get(raw).ctx() else { return false };
        let same = self.ast.lookup_local(ns, self.ast.decls.get(raw).name());
        same.iter_ordinary()
            .any(|d| mt.owner(d).unit == cur && key(d) == key(raw) && internal(self, d))
    }

    /// Whether unit `u` is a header unit.
    pub(super) fn module_is_header(&self, u: u16) -> bool {
        let u = self.ast.modules.units.get(usize::from(u));
        u.is_some_and(|u| u.kind == UnitKind::Header)
    }

    /// The declarations a lookup of `name` that found nothing would find
    /// if every reachable declaration were visible: the
    /// non-visible declarations clang's typo correction offers as the
    /// same name and diagnoses as a missing import
    /// (`Sema::diagnoseMissingImport`, [module.reach]/1). `qualifier`
    /// is the namespace of a qualified lookup. An unqualified lookup
    /// does not offer a declaration with module linkage of another
    /// module (clang 22 reports `use of undeclared identifier`), and a
    /// class scope never hides anything. `None` when nothing is found.
    pub(crate) fn module_hidden_lookup(
        &self,
        name: DeclName,
        qualifier: Option<DeclId>,
        kind: LookupKind,
    ) -> Option<Found> {
        if !self.ast.modules.active || !self.inst.stack.is_empty() {
            return None;
        }
        if let Some(q) = qualifier
            && !matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            return None;
        }
        self.modules.see_hidden.set(true);
        let found = match qualifier {
            Some(q) => self.lookup_qualified_dn(q, name, kind),
            None => self.lookup_name_dn(name, kind),
        };
        self.modules.see_hidden.set(false);
        let raw = *found.found.first()?;
        if qualifier.is_none() && !self.module_hidden_unqualified(raw) {
            return None;
        }
        Some(found)
    }

    /// A type-name `name` (qualified by the namespace `qualifier`) that
    /// names nothing visible but a reachable type: diagnosed as a missing
    /// import ([`Sema::module_diagnose_hidden`]) and classified as that
    /// type for recovery. `None` (nothing reported) otherwise.
    pub fn module_hidden_type(
        &mut self,
        name: kiln_source::symbol::Symbol,
        qualifier: Option<DeclId>,
        loc: Loc,
    ) -> Option<crate::decl::NameClass> {
        let dn = DeclName::ident(name);
        let found = self.module_hidden_lookup(dn, qualifier, LookupKind::Ordinary)?;
        let class = self.classify_found(&found);
        if !matches!(class, crate::decl::NameClass::Type(..)) {
            return None;
        }
        self.module_diagnose_hidden(&found, dn, loc);
        Some(class)
    }

    /// Lets lookup find non-visible declarations while a use already
    /// diagnosed by [`Sema::module_diagnose_hidden`] is rebuilt.
    pub(crate) fn modules_see_hidden(&self, on: bool) {
        self.modules.see_hidden.set(on);
    }

    /// True if an unqualified lookup offers the non-visible `raw` as a
    /// missing import: a global-module or an exported declaration, not
    /// one with module linkage of another module.
    fn module_hidden_unqualified(&self, raw: DeclId) -> bool {
        let mt = &self.ast.modules;
        let Some(d) = self.module_scope_decl(raw) else { return false };
        let o = mt.owner(d);
        !o.purview || o.exported || self.ast.entity_is_exported(d)
    }

    /// Reports the use at `loc` of the non-visible declaration `found`
    /// (from [`Sema::module_hidden_lookup`]) as clang 22 does: "declaration
    /// of 'x' must be imported from module 'M' before it is required" for a
    /// declaration in M's purview, "missing '#include'; 'x' must be
    /// declared before it is used" for a global-module one, with a note at
    /// the declaration. Recovery uses the declaration; an exported one
    /// makes its unit visible from now on (clang's
    /// `createImplicitModuleImportForErrorRecovery`), so it is reported
    /// once.
    pub(crate) fn module_diagnose_hidden(&mut self, found: &Found, name: DeclName, loc: Loc) {
        let (Some(&raw), Some(&d)) = (found.found.first(), found.decls.first()) else { return };
        let text = self.decl_name_str(name);
        // A declaration found through a using-declaration is noted at
        // the using-declaration's shadow (clang 22).
        let at = if self.kind_of(raw) == DeclKind::UsingShadow { raw } else { d };
        let note = self.diag(DiagId::note_module_decl_not_visible, self.ast.decls.get(at).loc());
        let mt = &self.ast.modules;
        let scope = self.module_scope_decl(raw);
        let o = scope.map(|s| mt.owner(s)).unwrap_or_default();
        // A partition's declarations name the module (clang 22).
        let module = o
            .purview
            .then(|| mt.units.get(usize::from(o.unit)))
            .flatten()
            .and_then(|u| u.module.clone());
        let exported = scope.is_some_and(|s| o.exported || self.ast.entity_is_exported(s));
        let msg = match module {
            Some(m) => self.diag(DiagId::sema_module_unimported_use, loc).arg(text).arg(m),
            None => match self.module_header_hint(self.ast.decls.get(d).loc()) {
                Some(h) => {
                    self.diag(DiagId::sema_module_unimported_use_header_name, loc).arg(text).arg(h)
                }
                None => self.diag(DiagId::sema_module_unimported_use_header, loc).arg(text),
            },
        };
        self.emit(msg.with_note(note));
        if o.purview && exported {
            self.module_make_visible(usize::from(o.unit));
        }
    }

    /// The header to suggest including for a declaration at `decl` (clang
    /// `Preprocessor::getHeaderToIncludeForDiagnostics`): walking out from
    /// the file holding `decl` along its `#include`s, the first
    /// include-guarded file, named as the preprocessor suggested
    /// ([`SourceManager::include_guarded_suggestion`]). The walk stops at
    /// the module unit, which lexes in its own range (no include
    /// location); an `#include` written with a macro is walked through,
    /// its include location being the macro name.
    ///
    /// [`SourceManager::include_guarded_suggestion`]:
    ///     kiln_source::SourceManager::include_guarded_suggestion
    #[expect(clippy::disallowed_methods, reason = "position: diagnostic text")]
    fn module_header_hint(&self, decl: Loc) -> Option<Box<str>> {
        let sm = self.diags.sm();
        let mut loc = sm.expansion_loc(decl);
        loop {
            let inc = sm.include_loc(loc);
            if !inc.is_valid() {
                return None;
            }
            let (file, _) = sm.offset_of(loc)?;
            if let Some(h) = sm.include_guarded_suggestion(file) {
                return Some(h);
            }
            loc = inc;
        }
    }

    /// Makes unit `u` and the units it re-exports visible from the current
    /// unit ([module.import]/7), for error recovery.
    fn module_make_visible(&mut self, u: usize) {
        let mut stack = vec![u];
        while let Some(u) = stack.pop() {
            if self.ambient().module_ambient.visible.get(u).copied().unwrap_or(true) {
                continue;
            }
            if let Some(v) = self.ambient_mut().module_ambient.visible.get_mut(u) {
                *v = true;
            }
            let Some(info) = self.ast.modules.units.get(u) else { continue };
            for (key, exported) in &info.imports {
                if *exported && let Some(&w) = self.modules.keys.get(key) {
                    stack.push(usize::from(w));
                }
            }
        }
    }

    fn module_visible_owner(&self, d: DeclId, o: Owner) -> bool {
        let ma = &self.ambient().module_ambient;
        self.ast.module_visible_owner(d, o, ma.cur(), &ma.visible, &ma.same)
    }

    /// ADL ([basic.lookup.argdep]/4): `raw` is found when it is visible,
    /// or when it is exported, attached to a named module `M`, and has the
    /// same innermost enclosing non-inline namespace as an associated
    /// entity (class or enumeration of `assoc`) attached to `M` (reachable
    /// through an import the current unit does not see). As clang 22, a
    /// non-exported function of M's interface is not found by an
    /// importer's ADL.
    ///
    /// During an instantiation everything reachable is visible (the
    /// instantiation context, [module.context]), except a TU-local
    /// (internal-linkage) declaration of another module unit (not a header
    /// unit): naming it would be ill-formed ([basic.link]/14), and clang 22
    /// does not find it.
    pub(crate) fn module_adl_visible(
        &self,
        raw: DeclId,
        assoc: &crate::overload::adl::AssocSet,
    ) -> bool {
        let mt = &self.ast.modules;
        if mt.active
            && !self.inst.stack.is_empty()
            && let Some(d) = self.module_scope_decl(raw)
            && let o = mt.owner(d)
            && o.unit != self.ambient_of_pattern().module_ambient.cur()
            && mt.units.get(usize::from(o.unit)).is_some_and(|u| u.kind.is_named())
            && internal(self, self.ast.strip_shadow(d))
        {
            return false;
        }
        if self.module_visible(raw) {
            return !self.module_header_twin(raw);
        }
        let exported = self
            .module_scope_decl(raw)
            .is_some_and(|d| mt.owner(d).exported || self.ast.entity_is_exported(d));
        if !exported {
            return false;
        }
        let Some(m) = mt.purview_module(raw) else { return false };
        let ns = self.innermost_non_inline_namespace(self.ast.strip_shadow(raw));
        assoc.classes.iter().chain(&assoc.enums).any(|&e| {
            mt.purview_module(e) == Some(m) && self.innermost_non_inline_namespace(e) == ns
        })
    }

    /// The innermost enclosing namespace of `d` that is not inline (its
    /// primary context; the translation unit for the global namespace).
    fn innermost_non_inline_namespace(&self, d: DeclId) -> Option<DeclId> {
        let mut ns = self.ast.innermost_namespace(d)?;
        while self.kind_of(ns) == DeclKind::Namespace
            && self
                .ast
                .decls
                .namespace(self.ast.first(ns))
                .is_some_and(kiln_ast::decl::NamespaceData::is_inline)
        {
            let p = self.ast.decls.get(ns).ctx()?;
            ns = self.ast.primary_context(p);
        }
        Some(ns)
    }

    /// Redeclaration lookup ([basic.link]/8): drops the declarations of
    /// another named module that are not exported (module linkage: a
    /// different entity) and internal-linkage declarations of other units.
    ///
    /// A declaration of another unit attached to another module (the global
    /// module counts as one) than the declaration made now is a different
    /// entity too, and the two conflict only if one precedes the other
    /// ([basic.scope.scope]/6): an exported name precedes only what follows
    /// its import ([basic.lookup.general]/2). One the current unit does not
    /// see is dropped: the importer's own declarations before
    /// `import M;` while M's purview is parsed, the global module fragment
    /// of another unit of M likewise, and the exported names of a module the
    /// current unit does not import (WP-5893).
    pub(crate) fn module_redecl_candidate(&self, raw: DeclId) -> bool {
        let mt = &self.ast.modules;
        if !mt.active {
            return true;
        }
        let Some(d) = self.module_scope_decl(raw) else { return true };
        let o = mt.owner(d);
        let cur = self.ambient().module_ambient.cur();
        if o.unit == cur {
            return true;
        }
        let e = self.ast.strip_shadow(d);
        if e != d && !o.purview {
            // A using-declaration has no linkage: only a visible one.
            return self.module_visible_redecl(raw).is_some();
        }
        if internal(self, e) {
            // An imported header unit's are declared here, as its other
            // declarations are (spec §6).
            return self.module_is_header(o.unit) && self.module_visible(raw);
        }
        if o.purview
            && self.ambient().module_ambient.same.get(usize::from(o.unit)).copied().unwrap_or(false)
        {
            return true;
        }
        if o.purview && !o.exported && !self.ast.entity_is_exported(d) {
            return false;
        }
        (!o.purview && !self.module_declares_attached())
            || self.module_visible_redecl(raw).is_some()
    }

    /// Whether a declaration made now is attached to a named module
    /// ([module.unit]/7): in a purview and in no linkage specification, at
    /// any depth.
    fn module_declares_attached(&self) -> bool {
        self.module_owner().purview
            && !self.scopes.iter().any(|s| {
                s.kind == ScopeKind::LinkageSpec
                    && s.entity.is_some_and(|e| self.kind_of(e) == DeclKind::LinkageSpec)
            })
    }

    /// Notes the using-directive `d` in `ctx` before it enters the lookup
    /// tables ([`kiln_ast::Ast::add_using_directive`]).
    pub(crate) fn module_note_directive(&mut self, ctx: DeclId, nominated: DeclId, d: DeclId) {
        if !self.ast.modules.active {
            return;
        }
        let nominated = self.ast.first(nominated);
        let mut cur = Some(self.ast.primary_context(self.ast.redecl_context(ctx)));
        while let Some(c) = cur {
            // One that is there without a note counts in every unit (a
            // snapshot prefix's).
            let notes = self.modules.directives.entry(c).or_default();
            if notes.iter().any(|&(n, _)| n == nominated)
                || !self.ast.lookup.using_directives(c).contains(&nominated)
            {
                notes.push((nominated, d));
            }
            let inline =
                self.ast.decls.namespace(c).is_some_and(kiln_ast::decl::NamespaceData::is_inline);
            cur = self.ast.decls.get(c).ctx().filter(|_| inline);
            cur = cur.map(|p| self.ast.primary_context(self.ast.redecl_context(p)));
        }
    }

    /// Whether a using-directive of namespace `ctx` for `nominated` counts in
    /// the current unit: only if one of them is visible,
    /// also when lookup sees hidden declarations.
    pub(crate) fn module_directive_visible(&self, ctx: DeclId, nominated: DeclId) -> bool {
        let Some(notes) = self.modules.directives.get(&ctx) else { return true };
        let mut of = notes.iter().filter(|&&(n, _)| n == nominated).peekable();
        of.peek().is_none() || {
            let see_hidden = self.modules.see_hidden.replace(false);
            let any = of.any(|&(_, d)| self.module_visible(d));
            self.modules.see_hidden.set(see_hidden);
            any
        }
    }

    /// The module that a declaration made now is attached to.
    pub(super) fn module_current_attachment(&self) -> Option<&str> {
        let unit = self.ast.modules.units.get(usize::from(self.module_current_unit()))?;
        if self.module_declares_attached() { unit.module.as_deref() } else { None }
    }

    /// The definition that the class or enumeration `d`, just returned by
    /// [`Sema::act_on_tag`], was merged into: what its declarators have as
    /// their type.
    pub fn module_merged_tag(&self, d: DeclId) -> Option<DeclId> {
        self.modules.merged_tag.filter(|&(m, _)| m == d).map(|(_, def)| def)
    }

    /// Whether `prev` is attached to another module than a declaration
    /// made now: a second declaration is ill-formed for that alone
    /// ([basic.link]).
    pub(crate) fn module_attached_elsewhere(&self, prev: DeclId) -> bool {
        self.ast.modules.active
            && self.ast.module_attachment(prev) != self.module_current_attachment()
    }

    /// The error at a second definition of `prev`, named `name`, in clang's
    /// words: a redefinition, or that the two belong to different modules.
    pub(crate) fn module_redefinition(&self, at: Loc, name: &str, prev: DeclId) -> Diag {
        if !self.module_attached_elsewhere(prev) {
            return self.diag(DiagId::sema_redefinition, at).arg(name);
        }
        self.diag(DiagId::sema_module_redecl_attachment, at)
            .arg(name)
            .arg(module_shown(self.module_current_attachment()))
            .arg(module_shown(self.ast.module_attachment(prev)))
    }

    /// A redeclaration in the current unit of `prev`, an entity of the
    /// global module declared only by units it does not see
    /// ([module.global.frag]/1: the global module is one module), that
    /// creates no declaration of its own (an opaque enum redeclaration):
    /// `prev` becomes visible here as if redeclared (clang gives the
    /// redeclaration its own visible decl). True if it did.
    pub(crate) fn module_merge_hidden_redecl(&mut self, prev: DeclId) -> bool {
        if !self.module_hidden_global(prev) && !self.text_again(prev) {
            return false;
        }
        self.module_merge_one(prev);
        true
    }

    /// A definition in the current unit of the entity `def` (a previous
    /// definition) defines, when `def` belongs to the global module of
    /// another unit: not a redefinition ([basic.def.odr]/15, the same
    /// entity defined in two units' global module fragments) but a merge
    /// (clang `Sema::makeMergedDefinitionVisible`, which demotes or skips
    /// the second definition). `def` (and the template it describes)
    /// becomes visible here and true is returned (spec/modules.md §6).
    pub(crate) fn module_merge_hidden_definition(&mut self, def: DeclId) -> bool {
        if !self.module_hidden_global(def) && !self.text_again(def) {
            return false;
        }
        self.module_warn_text_merged(def);
        self.module_merge_one(def);
        if let Some(t) = self.ast.described_template(def) {
            self.module_merge_one(t);
        }
        true
    }

    /// True if `d` is a declaration written at namespace scope (a member
    /// defined outside its class too) and attached to the global module
    /// that the current unit does not see: one of another named unit's
    /// global module fragment (never visible except by a merge,
    /// [module.global.frag]/3: the GMF is not exported), or one of a
    /// non-module unit or header unit the current unit does not import —
    /// the importer's own declarations before the `import` that built
    /// the current module unit in-process (another translation unit,
    /// [basic.def.odr]/15; WP-1156).
    pub(crate) fn module_hidden_global(&self, d: DeclId) -> bool {
        let mt = &self.ast.modules;
        if !mt.active || !self.inst.stack.is_empty() {
            return false;
        }
        let Some(s) = self
            .module_scope_decl(d)
            .or_else(|| self.out_of_line_member(d).and(Some(d)).filter(|&d| self.at_scope(d)))
        else {
            return false;
        };
        let o = mt.owner(s);
        o.unit != self.ambient().module_ambient.cur()
            && self.ast.module_attachment(s).is_none()
            && !self.module_visible_owner(s, o)
    }

    /// Whether `d` is written in another unit that is not an imported
    /// header unit: [`Self::module_hidden_global`], but also once merged.
    pub(crate) fn module_of_elsewhere(&self, d: DeclId) -> bool {
        let unit = self.ast.modules.owner(d).unit;
        let visible = &self.ambient().module_ambient.visible;
        self.ast.modules.active
            && unit != self.module_current_unit()
            && self.ast.module_attachment(d).is_none()
            && (self.text_again(d)
                || !(self.module_is_header(unit)
                    && visible.get(usize::from(unit)).copied().unwrap_or(false)))
    }

    /// Whether `d` is written at namespace scope.
    pub(super) fn at_scope(&self, d: DeclId) -> bool {
        self.ast.decls.lexical_ctx(d).is_some_and(|c| {
            matches!(
                self.kind_of(c),
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            )
        })
    }

    /// Merges the one declaration `d` into the current unit.
    fn module_merge_one(&mut self, d: DeclId) {
        let i = d.index();
        self.module_merge_range(DeclId::new(i), DeclId::new(i + 1));
    }

    /// Merges the declarations `[lo, hi)` of another unit into the current
    /// one (spec/modules.md §6): they become visible as if declared here.
    pub fn module_merge_range(&mut self, lo: DeclId, hi: DeclId) {
        let cur = usize::from(self.ambient().module_ambient.cur());
        let (lo, hi) = (lo.index(), hi.index());
        if lo >= hi {
            return;
        }
        self.note_merged_names(DeclId::new(lo), DeclId::new(hi));
        let Some(u) = self.ast.modules.units.get_mut(cur) else { return };
        let v = &mut u.merged;
        let k = v.partition_point(|&(a, _)| a < lo);
        v.insert(k, (lo, hi));
        // Coalesce with the neighbours.
        let i = if k > 0 && v[k - 1].1 >= v[k].0 { k - 1 } else { k };
        while i + 1 < v.len() && v[i].1 >= v[i + 1].0 {
            v[i].1 = v[i].1.max(v[i + 1].1);
            v.remove(i + 1);
        }
    }

    /// The main unit's module declaration, for the declaration image
    /// (spec/modules.md §11.11 "Part 2a"): its first token and `module`
    /// keyword, and whether a private module fragment follows.
    pub(crate) fn module_main_frame(&self) -> Option<(Loc, Loc, bool)> {
        let f = self.modules.frames.first()?;
        Some((f.module_kw, f.module_loc, f.private_loc.is_valid()))
    }

    /// A module or import directive of the current unit ended at main-file
    /// offset `end` (`None`: in an included file or a macro expansion);
    /// kept for the main unit only ([`Sema::module_preamble`]).
    pub fn module_note_directive_end(&mut self, end: Option<u32>) {
        if self.modules.frames.len() > 1 {
            return;
        }
        match end {
            Some(e) => self.modules.preamble.0 = Some(e),
            None => self.modules.preamble.1 = true,
        }
    }

    /// The main unit's preamble end and whether a directive left no
    /// offset ([`Sema::module_note_directive_end`]).
    pub(crate) fn module_preamble(&self) -> (Option<u32>, bool) {
        self.modules.preamble
    }

    /// The current unit's key (`M`, `M:P`; empty for the main file).
    pub(crate) fn module_current_key(&self) -> &str {
        self.ast
            .modules
            .units
            .get(usize::from(self.ambient().module_ambient.cur()))
            .map_or("", |u| u.key.as_str())
    }

    /// Records that the current unit holds the explicit instantiation
    /// definition of `d` (spec/modules.md §7 "Explicit instantiations"):
    /// codegen defines it in the unit that wrote it, or, for a header
    /// unit, in each importer.
    pub(crate) fn module_note_explicit_inst_def(&mut self, d: DeclId) {
        let first = self.ast.first(d);
        let unit = self.ambient().module_ambient.cur();
        self.ast.modules.note_explicit_inst_def(first, unit);
    }

    /// The current unit's index (spec/modules.md §6 dedup records).
    pub fn module_current_unit(&self) -> u16 {
        self.ambient().module_ambient.cur()
    }

    // -- [basic.link]/11 -----------------------------------------------------------

    /// Checks the redeclarations made since the last call: a redeclaration
    /// is attached to the same module as the previous declaration
    /// ([basic.link]/11), and an exported redeclaration does not follow
    /// one with module linkage ([module.interface]/6).
    pub fn module_check_links(&mut self) {
        if self.ast.modules.links.is_empty() {
            return;
        }
        let links = std::mem::take(&mut self.ast.modules.links);
        if !self.inst.stack.is_empty() {
            return;
        }
        for (d, prev) in links {
            let (dn, pn) = (self.ast.decls.get(d), self.ast.decls.get(prev));
            if dn.kind() == DeclKind::Namespace
                || dn.has(DeclFlags::IMPLICIT)
                || pn.has(DeclFlags::IMPLICIT)
            {
                continue;
            }
            // An out-of-line member is compared with its class: the member
            // declared in the class is attached like the class.
            let member_of = if self.module_scope_decl(d).is_some()
                || self.ast.is_block_scope_extern(d)
            {
                None
            } else if let Some(c) = self.out_of_line_member(d) {
                // An exported one already has "cannot export" (clang 22);
                // an explicit instantiation is not checked (spec/modules.md
                // §7 "Explicit instantiations").
                if self.ast.modules.owner(d).exported || self.ast.instantiated_from(d).is_some() {
                    continue;
                }
                Some(c)
            } else {
                continue;
            };
            // A declaration an instantiation made (a befriended function
            // of `It<char>`, instantiated in an importer) is attached
            // like the template's declaration it was instantiated from
            // ([module.unit]/7, [temp.friend]/1; WP-1314).
            let from = self.ast.instantiated_from(d).unwrap_or(d);
            let prev_from = member_of.map_or_else(
                || self.ast.instantiated_from(prev).unwrap_or(prev),
                |c| self.ast.first(c),
            );
            let (a, b) = (self.module_attachment(from), self.module_attachment(prev_from));
            let name = self.decl_name_str(dn.name());
            // A typedef-name is no entity: it may be declared again.
            let alias = matches!(dn.kind(), DeclKind::Typedef | DeclKind::TypeAlias);
            if a != b && !alias {
                let note = self.diag(DiagId::note_previous_declaration, pn.loc());
                let m = self
                    .diag(DiagId::sema_module_redecl_attachment, dn.loc())
                    .arg(name)
                    .arg(module_shown(a.as_deref()))
                    .arg(module_shown(b.as_deref()));
                self.emit(m.with_note(note));
                continue;
            }
            if member_of.is_some() || self.ast.is_block_scope_extern(d) {
                continue;
            }
            let mt = &self.ast.modules;
            let first_prev = self.ast.first(prev);
            let (od, op) = (mt.owner(d), mt.owner(first_prev));
            if od.exported
                && op.purview
                && !op.exported
                && a.is_some()
                && !self.ast.is_block_scope_extern(first_prev)
            {
                let note = self.diag(DiagId::note_previous_declaration, pn.loc());
                let m =
                    self.diag(DiagId::sema_module_export_redecl_module_linkage, dn.loc()).arg(name);
                self.emit(m.with_note(note));
            }
        }
    }

    /// Whether `d` redeclares a member of a class outside it (`void
    /// X::f() {}`, `int X::s;`, `struct X::N {}`): attached where it is
    /// written ([module.unit]/7), so [basic.link]/11 compares it with the
    /// member's declaration in the class (clang and GCC; WP-1634).
    /// Returns the class.
    fn out_of_line_member(&self, d: DeclId) -> Option<DeclId> {
        let c = self.ast.decls.get(d).ctx()?;
        (matches!(
            self.ast.decls.get(c).kind(),
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
        ) && self.ast.decls.lexical_ctx(d) != Some(c))
        .then_some(c)
    }

    /// The named module `d` is attached to ([module.unit]/7): its purview's
    /// module unless it is in a linkage specification.
    fn module_attachment(&self, d: DeclId) -> Option<String> {
        self.ast.module_attachment(d).map(str::to_owned)
    }

    /// Adds to the ambiguity `msg` about `name` which modules the first two
    /// of `decls` that correspond ([basic.scope.scope]/3) are attached to,
    /// if they differ: the text of the two is often the same (WP-5893).
    pub(crate) fn with_module_entities_note(
        &self,
        msg: Diag,
        name: DeclName,
        decls: &[DeclId],
    ) -> Diag {
        if !self.ast.modules.active {
            return msg;
        }
        let of = |d: DeclId| self.ast.module_attachment(self.ast.strip_shadow(d));
        let ty = |d: DeclId| {
            let n = self.ast.decls.get(self.ast.strip_shadow(d));
            (n.kind(), n.kind().is_function().then(|| n.ty().map(|t| self.ast.types.canonical(t))))
        };
        let pair = decls.iter().enumerate().find_map(|(i, &a)| {
            decls[i + 1..].iter().find(|&&b| of(a) != of(b) && ty(a) == ty(b)).map(|&b| (a, b))
        });
        let Some((a, b)) = pair else { return msg };
        let at = self.ast.decls.get(self.ast.strip_shadow(b)).loc();
        let note = self
            .diag(DiagId::note_module_different_entities, at)
            .arg(self.decl_name_str(name))
            .arg(module_shown(of(a)))
            .arg(module_shown(of(b)));
        msg.with_note(note)
    }
}
