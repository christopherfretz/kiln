//! DWARF debug information (spec/codegen.md "Debug information",
//! WP-814): clang's `CGDebugInfo`, driven by [`DebugOptions`].

/// clang's `codegenoptions::DebugInfoKind`, in increasing order of detail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DebugInfoKind {
    /// No debug information (`-g0`, the default).
    #[default]
    None,
    /// clang `LocTrackingOnly`: no debug information in the object
    /// (`emissionKind: NoDebug`), but subprograms and locations for the
    /// passes that need them: gcov's line tables (WP-941).
    LocTrackingOnly,
    /// `-gline-directives-only`: `.loc` directives, no line table CU.
    LineDirectivesOnly,
    /// `-gline-tables-only` / `-g1` / `-gmlt`: line tables only.
    LineTablesOnly,
    /// `-flimit-debug-info` without constructor homing.
    Limited,
    /// `-g` (clang's default): limited, with class definitions homed to
    /// the TU that defines a non-trivial constructor.
    Constructor,
    /// `-fstandalone-debug`: every used type in full.
    Full,
    /// `-fno-eliminate-unused-debug-types`: also unused types.
    UnusedTypes,
}

/// The debug information options of a compilation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugOptions {
    /// How much to emit.
    pub kind: DebugInfoKind,
    /// The `"Dwarf Version"` module flag (`-gdwarf-N`, 5 by default);
    /// clang emits it whenever a version was given, even at `-g0`.
    pub dwarf_version: Option<u32>,
    /// Column numbers in locations (`-gno-column-info` clears it).
    pub column_info: bool,
    /// `-fdebug-prefix-map=` / `-ffile-prefix-map=` pairs, in command
    /// line order (clang applies the last matching one first).
    pub prefix_map: Vec<(String, String)>,
    /// The compilation directory (`-fdebug-compilation-dir=`, else the
    /// working directory).
    pub comp_dir: String,
    /// `-gsplit-dwarf`: the `.dwo` file named by the CU's `splitDebugFilename`.
    pub split_dwarf_file: Option<String>,
    /// The main source file as named on the command line (the compile
    /// unit's file; clang `-main-file-name` joined to its directory).
    pub main_file: String,
    /// The main source buffer (its MD5 is the compile unit file's checksum).
    pub main_id: Option<kiln_source::FileId>,
    /// The `DW_LANG_*` of the compile unit.
    pub language: &'static str,
    /// The compile unit's `flags:` (`-grecord-command-line`: the
    /// command line, clang's `-dwarf-debug-flags`; WP-1411).
    pub flags: Option<String>,
    /// The compile unit's `nameTableKind:` (`None` by default, `GNU` for
    /// `-ggnu-pubnames`); `None` leaves the field out, LLVM's `Default`
    /// (`-gpubnames`; WP-1422).
    pub name_table_kind: Option<&'static str>,
    /// Whether a DWARF 5 `DIFile` carries its source's MD5
    /// (`-fno-kiln-debug-source-checksum` clears it; WP-1488): all files
    /// of the unit or none, as LLVM drops MD5 from the whole line table
    /// when one file lacks it.
    pub source_checksum: bool,
}

impl Default for DebugOptions {
    fn default() -> Self {
        DebugOptions {
            kind: DebugInfoKind::None,
            dwarf_version: None,
            column_info: true,
            prefix_map: Vec::new(),
            comp_dir: String::new(),
            split_dwarf_file: None,
            main_file: String::new(),
            main_id: None,
            language: "DW_LANG_C_plus_plus_14",
            flags: None,
            name_table_kind: Some("None"),
            source_checksum: true,
        }
    }
}

impl DebugOptions {
    /// Whether a compile unit is emitted (any `-g` but `-g0`).
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.kind > DebugInfoKind::None
    }

    /// clang `hasReducedDebugInfo`: variables and types, not only lines.
    #[must_use]
    pub fn reduced(&self) -> bool {
        self.kind >= DebugInfoKind::Limited
    }

    /// The `DW_LANG_*` for a C++ standard (clang `CreateCompileUnit`;
    /// DWARF 5's newer C++ codes are not used before clang 20's
    /// `-gstrict-dwarf` rules).
    #[must_use]
    pub fn language_for(
        cplusplus: bool,
        at_least_cxx11: bool,
        at_least_cxx14: bool,
    ) -> &'static str {
        match (cplusplus, at_least_cxx11, at_least_cxx14) {
            (false, ..) => "DW_LANG_C11",
            (true, _, true) => "DW_LANG_C_plus_plus_14",
            (true, true, false) => "DW_LANG_C_plus_plus_11",
            (true, false, false) => "DW_LANG_C_plus_plus",
        }
    }

    /// clang `remapDIPath`: the first matching prefix of the reversed map.
    #[must_use]
    pub fn remap(&self, path: &str) -> String {
        for (old, new) in self.prefix_map.iter().rev() {
            if let Some(rest) = path.strip_prefix(old.as_str()) {
                return format!("{new}{rest}");
            }
        }
        path.to_owned()
    }
}

pub(crate) mod func;
mod imported;
pub(crate) mod md5;
mod stmt;
mod types;

use std::borrow::Cow;

use kiln_ast::{DeclId, QualType};
use kiln_llvm::{MdField, MdKindId, MetadataId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use crate::module::Cg;

/// A specialized node's fields, in print order (`opt` reorders them).
/// Keys are static and `Raw` values usually are (WP-817: no per-node
/// string allocation for the class name, the keys or the enumerators).
pub(crate) struct Fields(pub Vec<(&'static str, MdField)>);

impl Default for Fields {
    fn default() -> Self {
        // Most DI nodes have under a dozen fields: one allocation.
        Fields(Vec::with_capacity(12))
    }
}

impl Fields {
    pub fn s(mut self, k: &'static str, v: &str) -> Self {
        self.0.push((k, MdField::Str(v.into())));
        self
    }
    pub fn u(mut self, k: &'static str, v: u64) -> Self {
        self.0.push((k, MdField::UInt(v)));
        self
    }
    pub fn i(mut self, k: &'static str, v: i64) -> Self {
        self.0.push((k, MdField::Int(v)));
        self
    }
    /// A node field, left out when null.
    pub fn n(mut self, k: &'static str, v: Option<MetadataId>) -> Self {
        if v.is_some() {
            self.0.push((k, MdField::Node(v)));
        }
        self
    }
    /// A node field printed even when null (`baseType: null`).
    pub fn nn(mut self, k: &'static str, v: Option<MetadataId>) -> Self {
        self.0.push((k, MdField::Node(v)));
        self
    }
    pub fn raw(mut self, k: &'static str, v: impl Into<Cow<'static, str>>) -> Self {
        self.0.push((k, MdField::Raw(v.into())));
        self
    }
    pub fn b(mut self, k: &'static str, v: bool) -> Self {
        self.0.push((k, MdField::Bool(v)));
        self
    }
    /// `flags:` when any are set (`DIFlagA | DIFlagB`).
    pub fn flags(self, k: &'static str, f: &[&'static str]) -> Self {
        match f {
            [] => self,
            [one] => self.raw(k, *one),
            _ => self.raw(k, f.join(" | ")),
        }
    }
    /// `spFlags:`, always printed (none reads as `isDefinition: true`).
    pub fn sp_flags(self, f: &[&'static str]) -> Self {
        match f {
            [] => self.raw("spFlags", "0"),
            [one] => self.raw("spFlags", *one),
            _ => self.raw("spFlags", f.join(" | ")),
        }
    }
}
/// The location an `ApplyDebugLocation` replaced (`None` when the builder
/// had none), for [`Cg::dbg_restore`].
#[must_use]
#[derive(Clone, Copy)]
pub(crate) struct DbgSaved(Option<MetadataId>);

/// The module's debug information state (clang `CGDebugInfo`); present
/// only when [`DebugOptions::enabled`].
pub(crate) struct Di<'a> {
    pub sm: &'a SourceManager,
    /// The `dbg` metadata kind.
    pub dbg: MdKindId,
    pub cu: MetadataId,
    /// `!DIExpression()`.
    pub empty_expr: MetadataId,
    /// `!{}`.
    /// Files by presumed name.
    files: FxHashMap<Box<str>, MetadataId>,
    /// `DILocation`s by (line, column, scope).
    locs: FxHashMap<(u32, u32, MetadataId), MetadataId>,
    /// Types (as written, after clang's `UnwrapTypeForDebugInfo`).
    pub types: FxHashMap<QualType, Option<MetadataId>>,
    /// Class placeholders by definition, completed at the end of the
    /// unit as a definition or a declaration (clang's type homing).
    pub classes: FxHashMap<DeclId, MetadataId>,
    pub class_order: Vec<DeclId>,
    /// Classes whose definition is already being built (cycle guard).
    pub completed: FxHashSet<DeclId>,
    /// Classes homed by a constructor (clang `completeUnusedClass`),
    /// kept in the unit's retained types.
    pub retained_classes: Vec<DeclId>,
    /// Function scopes by first declaration (clang `RegionMap`).
    pub regions: FxHashMap<DeclId, MetadataId>,
    /// `__vtbl_ptr_type *`.
    pub vtbl_ptr: Option<MetadataId>,
    /// Member function declarations by first declaration.
    pub decl_sps: FxHashMap<DeclId, MetadataId>,
    /// Namespaces by first declaration.
    pub namespaces: FxHashMap<DeclId, MetadataId>,
    /// Global variable expressions by first declaration.
    pub gves: FxHashMap<DeclId, MetadataId>,
    /// Static data member declarations by first declaration.
    pub static_members: FxHashMap<DeclId, MetadataId>,
    pub enums: Vec<MetadataId>,
    pub retained: Vec<MetadataId>,
    pub globals: Vec<MetadataId>,
    /// The compile unit's imported entities (namespace scope, WP-1365).
    pub imported: Vec<MetadataId>,
    /// clang `NamespaceAliasCache`: imported entities by alias.
    pub ns_aliases: FxHashMap<DeclId, MetadataId>,
    /// Using-declarations of functions and variables, resolved at the end
    /// of the unit (clang `FwdDeclReplaceMap`).
    pending_imports: Vec<PendingImport>,
    /// (scope, entity, file, line) of the pending ones: an identical
    /// entity is kept once (LLVM uniquing).
    import_keys: FxHashSet<(MetadataId, DeclId, MetadataId, u32)>,
    /// clang `SizeExprCache`: a variable length array dimension's
    /// `DISubrange` count (its `__vla_exprN` variable, or a constant),
    /// by the dimension's size expression (WP-1445).
    pub vla_counts: FxHashMap<kiln_ast::ExprId, MdField>,
    /// During the top-level walk, the next top-level declaration: what
    /// clang has parsed when it emits the current one (invalid for the
    /// last one: everything; `None` after the walk; WP-1445).
    pub top_cut: Option<Loc>,
}

/// An imported entity whose `entity:` is a function or variable not
/// known before the end of the unit (definition or declaration).
struct PendingImport {
    /// The `distinct` placeholder, replaced by the uniqued entity.
    node: MetadataId,
    /// The function or variable.
    target: DeclId,
    /// Its fields, `entity: null` to fill in.
    fields: Vec<(&'static str, MdField)>,
}

impl<'a> Cg<'a> {
    /// Starts debug information for the unit (clang `CGDebugInfo`'s
    /// constructor and `CreateCompileUnit`): the compile unit is the
    /// first `!llvm.dbg.cu`.
    pub(crate) fn start_debug_info(&mut self, sm: &'a SourceManager) {
        let o = &self.opts.debug;
        if !o.enabled() {
            return;
        }
        let mut name = if o.main_file.is_empty() { "<stdin>" } else { o.main_file.as_str() };
        while let Some(r) = name.strip_prefix("./") {
            name = r;
        }
        let checksum =
            o.main_id.filter(|_| o.source_checksum).map(|f| md5::hex(sm.text(f).as_bytes()));
        let cu_file = self.di_create_file(name, checksum.as_deref(), true);
        let kind = match o.kind {
            DebugInfoKind::LocTrackingOnly => "NoDebug",
            DebugInfoKind::LineDirectivesOnly => "DebugDirectivesOnly",
            DebugInfoKind::LineTablesOnly => "LineTablesOnly",
            _ => "FullDebug",
        };
        let mut f = Fields::default()
            .raw("language", o.language)
            .n("file", Some(cu_file))
            .s("producer", &self.opts.ident)
            .b("isOptimized", self.opts.opt_level > 0);
        if let Some(flags) = &o.flags {
            f = f.s("flags", flags);
        }
        f = f.u("runtimeVersion", 0);
        if let Some(dwo) = &o.split_dwarf_file {
            f = f.s("splitDebugFilename", dwo);
        }
        f = f.raw("emissionKind", kind).b("splitDebugInlining", false);
        if let Some(k) = o.name_table_kind {
            f = f.raw("nameTableKind", k);
        }
        let cu = self.m.md_specialized("DICompileUnit", true, f.0);
        self.m.add_named_metadata("llvm.dbg.cu", &[cu]);
        let dbg = self.m.md_kind("dbg");
        let empty_expr = self.m.md_specialized("DIExpression", false, Vec::new());
        self.di = Some(Box::new(Di {
            sm,
            dbg,
            cu,
            empty_expr,
            files: FxHashMap::default(),
            locs: FxHashMap::default(),
            types: FxHashMap::default(),
            classes: FxHashMap::default(),
            class_order: Vec::new(),
            completed: FxHashSet::default(),
            retained_classes: Vec::new(),
            regions: FxHashMap::default(),
            vtbl_ptr: None,
            decl_sps: FxHashMap::default(),
            namespaces: FxHashMap::default(),
            gves: FxHashMap::default(),
            static_members: FxHashMap::default(),
            enums: Vec::new(),
            retained: Vec::new(),
            globals: Vec::new(),
            imported: Vec::new(),
            ns_aliases: FxHashMap::default(),
            pending_imports: Vec::new(),
            import_keys: FxHashSet::default(),
            vla_counts: FxHashMap::default(),
            top_cut: None,
        }));
    }

    /// clang `CGDebugInfo::createFile`: the remapped name split against
    /// the remapped compilation directory.
    ///
    /// `cu`: the compile unit's file, which `CreateCompileUnit` names as
    /// given, in the compilation directory (no common-prefix split).
    fn di_create_file(&mut self, name: &str, checksum: Option<&str>, cu: bool) -> MetadataId {
        let o = &self.opts.debug;
        let file = o.remap(name);
        let cur = o.remap(&o.comp_dir);
        let (dir, file) =
            if cu { (cur, file) } else { split_against(&file, &cur, name.starts_with('/')) };
        let mut f = Fields::default().s("filename", &file).s("directory", &dir);
        // clang computes no checksum without a DWARF version (location
        // tracking only).
        let dwarf = if o.kind == DebugInfoKind::LocTrackingOnly { 0 } else { 5 };
        // WP-1488: off means no file is hashed at all.
        debug_assert!(o.source_checksum || checksum.is_none(), "checksum computed while off");
        if let Some(c) = checksum.filter(|_| o.dwarf_version.unwrap_or(dwarf) >= 5) {
            f = f.raw("checksumkind", "CSK_MD5").s("checksum", c);
        }
        self.m.md_specialized("DIFile", false, f.0)
    }

    /// clang `getOrCreateFile`: the file of `loc`'s presumed position
    /// ([`Self::di_main_file`] for an invalid location).
    #[expect(clippy::disallowed_methods, reason = "position: debuginfo metadata")]
    pub(crate) fn di_file(&mut self, loc: Loc) -> MetadataId {
        let Some(di) = self.di.as_deref() else { unreachable_md() };
        let sm = di.sm;
        let Some(p) = sm.presumed_line_col(loc) else { return self.di_main_file() };
        let name = sm.presumed_file_name(&p, loc);
        if let Some(&f) = di.files.get(name.as_str()) {
            return f;
        }
        // A `#line` name has no buffer to checksum.
        let checksum = (self.opts.debug.source_checksum && p.file_name == sm.file_name(p.file))
            .then(|| md5::hex(sm.text(p.file).as_bytes()));
        let f = self.di_create_file(&name, checksum.as_deref(), false);
        if let Some(di) = self.di.as_deref_mut() {
            di.files.insert(name.into(), f);
        }
        f
    }

    /// clang `getOrCreateFile` of an invalid location (an implicit
    /// declaration such as `__SVInt32_t`; WP-910): the compile unit's file
    /// name made a file like any other (split against the compilation
    /// directory), not the unit's own `DIFile`.
    pub(crate) fn di_main_file(&mut self) -> MetadataId {
        let o = &self.opts.debug;
        let mut name = if o.main_file.is_empty() { "<stdin>" } else { o.main_file.as_str() };
        while let Some(r) = name.strip_prefix("./") {
            name = r;
        }
        let name = name.to_owned();
        let Some(di) = self.di.as_deref() else { unreachable_md() };
        if let Some(&f) = di.files.get(name.as_str()) {
            return f;
        }
        let checksum =
            o.main_id.filter(|_| o.source_checksum).map(|f| md5::hex(di.sm.text(f).as_bytes()));
        let f = self.di_create_file(&name, checksum.as_deref(), false);
        if let Some(di) = self.di.as_deref_mut() {
            di.files.insert(name.into(), f);
        }
        f
    }

    /// clang `getLineNumber` (0 for an invalid location).
    #[expect(clippy::disallowed_methods, reason = "position: debuginfo metadata")]
    pub(crate) fn di_line(&self, loc: Loc) -> u32 {
        self.di.as_deref().and_then(|d| d.sm.presumed_line_col(loc)).map_or(0, |p| p.line)
    }

    /// A `DILocation` of `loc` in `scope`; `None` when `loc` is invalid.
    #[expect(clippy::disallowed_methods, reason = "position: debuginfo metadata")]
    pub(crate) fn di_location(&mut self, loc: Loc, scope: MetadataId) -> Option<MetadataId> {
        let di = self.di.as_deref()?;
        let p = di.sm.presumed_line_col(loc)?;
        let col = if self.opts.debug.column_info { p.col } else { 0 };
        Some(self.di_location_at(p.line, col, scope))
    }

    /// The `DILocation` `line:col` in `scope`.
    pub(crate) fn di_location_at(&mut self, line: u32, col: u32, scope: MetadataId) -> MetadataId {
        let key = (line, col, scope);
        if let Some(&l) = self.di.as_deref().and_then(|d| d.locs.get(&key)) {
            return l;
        }
        let mut f = Fields::default().u("line", u64::from(line));
        if col != 0 {
            f = f.u("column", u64::from(col));
        }
        let l = self.m.md_specialized("DILocation", false, f.n("scope", Some(scope)).0);
        if let Some(d) = self.di.as_deref_mut() {
            d.locs.insert(key, l);
        }
        l
    }

    /// clang `CGDebugInfo::finalize`: never-completed class placeholders
    /// become declarations; the compile unit gets its enums, retained
    /// types, globals and imported entities.
    pub(crate) fn finish_debug_info(&mut self) {
        // Before the classes are completed: a declaration's type may
        // name one.
        self.di_resolve_imports();
        let Some(order) = self.di.as_deref().map(|d| d.class_order.clone()) else { return };
        for rd in order {
            let (done, p) = match self.di.as_deref() {
                Some(d) => (d.completed.contains(&rd), d.classes[&rd]),
                None => return,
            };
            if !done {
                let node = self.di_class_decl(rd);
                let _ = self.m.md_replace(p, node);
            }
        }
        let Some(d) = self.di.as_deref_mut() else { return };
        let homed: Vec<DeclId> = std::mem::take(&mut d.retained_classes);
        let mut retained = std::mem::take(&mut d.retained);
        for rd in homed {
            if let Some(&p) = self.di.as_deref().and_then(|d| d.classes.get(&rd))
                && !retained.contains(&p)
            {
                retained.push(p);
            }
        }
        let Some(d) = self.di.as_deref() else { return };
        let (cu, lists) = (
            d.cu,
            [
                ("enums", d.enums.clone()),
                ("retainedTypes", retained),
                ("globals", d.globals.clone()),
                ("imports", d.imported.clone()),
            ],
        );
        for (k, v) in lists {
            if !v.is_empty() {
                let ops: Vec<Option<MetadataId>> = v.into_iter().map(Some).collect();
                let t = self.m.md_tuple(&ops);
                let _ = self.m.md_set_field(cu, k, MdField::Node(Some(t)));
            }
        }
    }

    // ---- function locations (clang `CodeGenFunction` + `CGDebugInfo`) ---

    /// Whether the current function has debug locations.
    #[inline]
    pub(crate) fn dbg_on(&self) -> bool {
        self.f.fir.dbg.as_deref().is_some_and(|d| d.disabled == 0)
    }

    /// clang `EmitCallArg`'s `DisableDebugLocationUpdates`: a default
    /// argument (`off`) is emitted with the function's debug information
    /// off (`CGF.disableDebugInfo()`), so its expressions, which carry
    /// the parameter's locations, keep the call's location. Returns
    /// whether it was disabled, for [`Self::dbg_enable`].
    pub(crate) fn dbg_disable(&mut self, off: bool) -> bool {
        match self.f.fir.dbg.as_deref_mut() {
            Some(d) if off => {
                d.disabled += 1;
                true
            }
            _ => false,
        }
    }

    /// Ends [`Self::dbg_disable`].
    pub(crate) fn dbg_enable(&mut self, was: bool) {
        if was && let Some(d) = self.f.fir.dbg.as_deref_mut() {
            d.disabled -= 1;
        }
    }

    /// clang `CGDebugInfo::setLocation` + `EmitLocation`: a valid `loc`
    /// becomes `CurLoc`; the builder location becomes `CurLoc` in the
    /// innermost scope (nothing while `CurLoc` is invalid).
    pub(crate) fn dbg_emit_location(&mut self, loc: Loc) {
        if !self.dbg_on() {
            return;
        }
        let Some(d) = self.f.fir.dbg.as_deref_mut() else { return };
        if loc != Loc::INVALID {
            d.cur_loc = loc;
        }
        let (cur, scope) = (d.cur_loc, d.scope());
        if let Some(l) = self.di_location(cur, scope) {
            self.f.fir.set_dbg_loc(Some(l));
        }
    }

    /// clang `EmitStopPoint`.
    pub(crate) fn dbg_stop_point(&mut self, loc: Loc) {
        if !self.dbg_on() {
            return;
        }
        self.dbg_emit_location(loc);
        if let Some(d) = self.f.fir.dbg.as_deref_mut() {
            d.last_stop = loc;
        }
    }

    /// clang `ApplyDebugLocation(CGF, Loc)`'s constructor: returns the
    /// location to restore (`None` when the function has none).
    /// Expression locations are always on (clang
    /// `getExpressionLocationsEnabled` without `CodeView`).
    #[inline]
    pub(crate) fn dbg_apply(&mut self, loc: Loc) -> Option<DbgSaved> {
        if !self.dbg_on() {
            return None;
        }
        let d = self.f.fir.dbg.as_deref()?;
        let orig = d.loc;
        if loc == Loc::INVALID {
            let scope = d.scope();
            let l = self.di_location_at(0, 0, scope);
            self.f.fir.set_dbg_loc(Some(l));
        } else {
            self.dbg_emit_location(loc);
        }
        Some(DbgSaved(orig))
    }

    /// clang `ApplyDebugLocation::CreateDefaultArtificial(CGF, Loc)`:
    /// only when the builder has a location.
    pub(crate) fn dbg_apply_default_artificial(&mut self, loc: Loc) -> Option<DbgSaved> {
        if !self.dbg_on() {
            return None;
        }
        let d = self.f.fir.dbg.as_deref()?;
        if d.loc.is_none() {
            return Some(DbgSaved(None));
        }
        self.dbg_apply(loc)
    }

    /// clang `~ApplyDebugLocation`.
    #[inline]
    pub(crate) fn dbg_restore(&mut self, saved: Option<DbgSaved>) {
        if let Some(DbgSaved(l)) = saved {
            self.f.fir.set_dbg_loc(l);
        }
    }

    /// clang `LexicalScope`'s constructor (`EmitLexicalBlockStart`): the
    /// location becomes `begin` in the enclosing scope, then a block
    /// starting there is pushed (not with line tables only). Returns
    /// whether a scope was entered (to pass to [`Self::dbg_block_end`]).
    pub(crate) fn dbg_block_start(&mut self, begin: Loc) -> bool {
        if !self.dbg_on() {
            return false;
        }
        let Some(d) = self.f.fir.dbg.as_deref_mut() else { return false };
        if begin != Loc::INVALID {
            d.cur_loc = begin;
        }
        let (scope, cur) = (d.scope(), d.cur_loc);
        let (line, col) = self.di_line_col(begin);
        let l = self.di_location_at(line, col, scope);
        self.f.fir.set_dbg_loc(Some(l));
        if self.opts.debug.kind <= DebugInfoKind::LineTablesOnly {
            return true;
        }
        let file = self.di_file(cur);
        let (line, col) = self.di_line_col(cur);
        let mut f = Fields::default()
            .n("scope", Some(scope))
            .n("file", Some(file))
            .u("line", u64::from(line));
        if col != 0 {
            f = f.u("column", u64::from(col));
        }
        let b = self.m.md_specialized("DILexicalBlock", true, f.0);
        if let Some(d) = self.f.fir.dbg.as_deref_mut() {
            d.scopes.push(b);
        }
        true
    }

    /// clang `~LexicalScope`'s `EmitLexicalBlockEnd`: the location becomes
    /// `end` in the block, which is popped.
    pub(crate) fn dbg_block_end(&mut self, started: bool, end: Loc) {
        if !started || !self.dbg_on() {
            return;
        }
        self.dbg_emit_location(end);
        if self.opts.debug.kind <= DebugInfoKind::LineTablesOnly {
            return;
        }
        if let Some(d) = self.f.fir.dbg.as_deref_mut()
            && d.scopes.len() > 1
        {
            d.scopes.pop();
        }
    }

    /// (line, column) of `loc` as locations print it (0, 0 if invalid).
    #[expect(clippy::disallowed_methods, reason = "position: debuginfo metadata")]
    pub(crate) fn di_line_col(&self, loc: Loc) -> (u32, u32) {
        match self.di.as_deref().and_then(|d| d.sm.presumed_line_col(loc)) {
            Some(p) => (p.line, if self.opts.debug.column_info { p.col } else { 0 }),
            None => (0, 0),
        }
    }
}

#[cold]
fn unreachable_md() -> ! {
    unreachable!("debug information queried at -g0")
}

/// clang `createFile`'s directory/file split of `file` against the
/// compilation directory `cur`: an absolute name loses the common prefix
/// unless it is only the root; a relative one keeps `cur` as directory.
fn split_against(file: &str, cur: &str, was_absolute: bool) -> (String, String) {
    if !file.starts_with('/') {
        let dir = if was_absolute { String::new() } else { cur.to_owned() };
        return (dir, file.to_owned());
    }
    let fc: Vec<&str> = components(file);
    let cc: Vec<&str> = components(cur);
    let common = fc.iter().zip(&cc).take_while(|(a, b)| a == b).count();
    if common <= 1 {
        return (String::new(), file.to_owned());
    }
    (join(&fc[..common]), join(&fc[common..]).trim_start_matches('/').to_owned())
}

/// `llvm::sys::path` components: the root `/`, then each non-empty name
/// (`.` kept, as LLVM keeps it).
fn components(p: &str) -> Vec<&str> {
    let mut v = Vec::new();
    if p.starts_with('/') {
        v.push("/");
    }
    v.extend(p.split('/').filter(|c| !c.is_empty()));
    v
}

/// `llvm::sys::path::append` of `parts`.
fn join(parts: &[&str]) -> String {
    let mut s = String::new();
    for p in parts {
        if *p == "/" {
            s.push('/');
            continue;
        }
        if !s.is_empty() && !s.ends_with('/') {
            s.push('/');
        }
        s.push_str(p);
    }
    s
}

/// True if `a` precedes `b` in the translation unit (clang
/// `isBeforeInTranslationUnit`): the two locations' include chains are
/// compared at their nearest common file.
#[expect(clippy::disallowed_methods, reason = "position: debuginfo metadata")]
pub(crate) fn before_in_tu(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    let chain = |l: Loc| {
        let mut v = Vec::new();
        let mut l = sm.expansion_loc(l);
        while let Some((f, off)) = sm.offset_of(l) {
            v.push((f, off));
            let inc = sm.include_loc(l);
            if !inc.is_valid() || v.len() > 256 {
                break;
            }
            l = sm.expansion_loc(inc);
        }
        v
    };
    let (ca, cb) = (chain(a), chain(b));
    for (i, &(fa, oa)) in ca.iter().enumerate() {
        if let Some(j) = cb.iter().position(|&(fb, _)| fb == fa) {
            let ob = cb[j].1;
            return oa < ob || (oa == ob && i < j);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::split_against;

    #[test]
    fn file_split_matches_clang() {
        let s = |f, c| split_against(f, c, f.starts_with('/'));
        assert_eq!(s("a.cpp", "/w"), ("/w".into(), "a.cpp".into()));
        assert_eq!(s("../t/x.cpp", "/w/c"), ("/w/c".into(), "../t/x.cpp".into()));
        assert_eq!(s("/w/c/x.h", "/w/c"), ("/w/c".into(), "x.h".into()));
        assert_eq!(s("/w/d/x.h", "/w/c"), ("/w".into(), "d/x.h".into()));
        assert_eq!(s("/usr/include/x.h", "/w/c"), (String::new(), "/usr/include/x.h".into()));
        // A remapped relative name of an absolute path has no directory.
        assert_eq!(split_against("x/a.cpp", "/w", true), (String::new(), "x/a.cpp".into()));
    }
}
