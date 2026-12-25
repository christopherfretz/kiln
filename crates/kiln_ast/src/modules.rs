//! Module ownership of declarations (spec/modules.md §5): the units of an
//! invocation, their imports, and the owner of every declaration. Written
//! by sema, read by lookup, the mangler and codegen. A BMI (part B) would
//! serialise this table with the AST.

use kiln_source::fx::FxHashMap;

use crate::ids::DeclId;

/// The kind of a translation unit or imported unit ([module.unit]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, kiln_snap::Snap)]
pub enum UnitKind {
    /// A translation unit with no module declaration.
    #[default]
    NonModule,
    /// A header unit ([module.import]/5).
    Header,
    /// `export module M;`.
    Interface,
    /// `module M;`.
    Implementation,
    /// `export module M:P;`.
    PartitionInterface,
    /// `module M:P;`.
    PartitionImplementation,
}

impl UnitKind {
    /// A unit of a named module.
    pub fn is_named(self) -> bool {
        !matches!(self, UnitKind::NonModule | UnitKind::Header)
    }

    /// A module interface unit ([module.unit]/2).
    pub fn is_interface(self) -> bool {
        matches!(self, UnitKind::Interface | UnitKind::PartitionInterface)
    }
}

/// One unit: the main file (unit 0) or an imported unit.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct UnitInfo {
    /// The key the preprocessor gave the unit (module name, `M:P`, or `"`
    /// and a header path); empty for unit 0.
    pub key: String,
    /// Its kind, known after its module declaration.
    pub kind: UnitKind,
    /// The named module (`M.N`) of a named module unit.
    pub module: Option<String>,
    /// The partition (`P`) of a partition unit.
    pub partition: Option<String>,
    /// Imported unit keys, with `export import`.
    pub imports: Vec<(String, bool)>,
    /// Declaration id ranges `[lo, hi)` of other units this unit saw again
    /// in its own text (spec/modules.md §6): visible as if declared here.
    pub merged: Vec<(u32, u32)>,
    /// The first declaration id of the unit's private module fragment, which
    /// extends to the unit's end ([module.private.frag]/1; WP-6408).
    pub private_from: Option<u32>,
}

impl UnitInfo {
    /// Whether the unit saw the declaration with id `i`, another unit's,
    /// again in its own text ([`UnitInfo::merged`]).
    pub fn saw_again(&self, i: u32) -> bool {
        let k = self.merged.partition_point(|&(_, hi)| hi <= i);
        self.merged.get(k).is_some_and(|&(lo, _)| lo <= i)
    }
}

/// The owner of a declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, kiln_snap::Snap)]
pub struct Owner {
    /// The unit (index into [`ModuleTable::units`]).
    pub unit: u16,
    /// In the unit's module purview ([module.unit]/5).
    pub purview: bool,
    /// Exported ([module.interface]).
    pub exported: bool,
}

/// Units and declaration ownership.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct ModuleTable {
    /// The units; unit 0 is the main file.
    pub units: Vec<UnitInfo>,
    /// `(first declaration index, owner)`, sorted: the owner of every
    /// declaration from that index on.
    points: Vec<(u32, Owner)>,
    /// Modules are in use (a module or import directive was seen, or the
    /// main file may hold one): ownership is tracked.
    pub active: bool,
    /// `(new declaration, previous declaration)` redeclaration links made
    /// while active, for sema's [basic.link]/11 check (drained by it).
    pub links: Vec<(DeclId, DeclId)>,
    /// The unit whose text holds the explicit instantiation definition of
    /// each specialization or member (its first declaration) explicitly
    /// instantiated while active ([temp.explicit]/10; spec/modules.md §7
    /// "Explicit instantiations"). Only this compilation's own runs are
    /// listed: a definition a module file carries in its records is the
    /// module's.
    explicit_defs: FxHashMap<DeclId, u16>,
}

impl ModuleTable {
    /// The owner of `d` (unit 0, not in a purview, before any change).
    pub fn owner(&self, d: DeclId) -> Owner {
        let i = d.index();
        match self.points.partition_point(|&(at, _)| at <= i) {
            0 => Owner::default(),
            n => self.points[n - 1].1,
        }
    }

    /// Declarations from index `from` on are owned by `o`.
    pub fn set_owner_from(&mut self, from: DeclId, o: Owner) {
        let from = from.index();
        if self.points.last().map_or(Owner::default(), |p| p.1) == o {
            return;
        }
        while self.points.last().is_some_and(|p| p.0 >= from) {
            self.points.pop();
        }
        if self.points.last().map_or(Owner::default(), |p| p.1) != o {
            self.points.push((from, o));
        }
    }

    /// The unit in whose private module fragment `d` was made, if any: no
    /// other unit reaches a definition there ([module.reach]/3). `None` when
    /// another unit has the definition in its own text too.
    pub fn private_unit(&self, d: DeclId) -> Option<u16> {
        let (unit, i) = (self.owner(d).unit, d.index());
        let from = self.units.get(usize::from(unit))?.private_from?;
        (i >= from && !self.units.iter().any(|u| u.saw_again(i))).then_some(unit)
    }

    /// Whether units `a` and `b` are one unit or units of one named module.
    pub fn same_module(&self, a: u16, b: u16) -> bool {
        let module = |u: u16| self.units.get(usize::from(u)).and_then(|u| u.module.as_deref());
        a == b || module(a).is_some_and(|m| module(b) == Some(m))
    }

    /// The named module `d` is attached to by its owner (not considering
    /// linkage specifications): `Some` for a declaration in a purview.
    pub fn purview_module(&self, d: DeclId) -> Option<&str> {
        let o = self.owner(d);
        if !o.purview {
            return None;
        }
        self.units.get(usize::from(o.unit))?.module.as_deref()
    }

    /// The unit whose preprocessor key is `key`.
    pub fn unit_by_key(&self, key: &str) -> Option<u16> {
        let i = self.units.iter().position(|u| u.key == key)?;
        u16::try_from(i).ok()
    }

    /// True if `d` is owned by an imported named-module unit, in its
    /// purview or its global module fragment: a non-inline definition
    /// belongs to that unit's object file (spec/modules.md §7).
    pub fn is_imported_named_unit_decl(&self, d: DeclId) -> bool {
        self.is_imported_named_unit(self.owner(d).unit)
    }

    /// Records that unit `unit` holds the explicit instantiation
    /// definition of `first` (no-op while inactive).
    pub fn note_explicit_inst_def(&mut self, first: DeclId, unit: u16) {
        if self.active {
            self.explicit_defs.insert(first, unit);
        }
    }

    /// The unit holding the explicit instantiation definition of `first`,
    /// as recorded by [`Self::note_explicit_inst_def`].
    pub fn explicit_inst_def_unit(&self, first: DeclId) -> Option<u16> {
        self.explicit_defs.get(&first).copied()
    }

    /// True if unit `unit` is an imported named-module unit (its object
    /// file, not this one, defines what it owns; spec/modules.md §7).
    pub fn is_imported_named_unit(&self, unit: u16) -> bool {
        unit != 0 && self.units.get(usize::from(unit)).is_some_and(|u| u.kind.is_named())
    }
}

/// Precomputed module-unit visibility from one unit (spec/modules.md §5)
/// for read-only lookups on a finished [`crate::Ast`] without a live `Sema`.
#[derive(Clone, Debug, Default)]
pub struct ModuleVisibility {
    active: bool,
    cur: u16,
    visible: Vec<bool>,
    same: Vec<bool>,
}

impl ModuleVisibility {
    /// True when module visibility tracking is active on the AST.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl ModuleTable {
    /// Precomputes unit-level module visibility as seen from unit `cur`
    /// (`0` for the main translation unit), matching `Sema::module_recompute`.
    /// Allocates nothing when `!self.active`.
    pub fn visibility_for_unit(&self, cur: u16) -> ModuleVisibility {
        if !self.active {
            return ModuleVisibility::default();
        }
        let units = &self.units;
        let n = units.len();
        let cur_idx = usize::from(cur);
        let cur_mod =
            units.get(cur_idx).filter(|u| u.kind.is_named()).and_then(|u| u.module.as_deref());
        let same: Vec<bool> = units
            .iter()
            .map(|u| u.kind.is_named() && cur_mod.is_some() && u.module.as_deref() == cur_mod)
            .collect();
        let keys: FxHashMap<&str, usize> =
            units.iter().enumerate().map(|(i, u)| (u.key.as_str(), i)).collect();
        let mut vis = vec![false; n];
        if let Some(v) = vis.get_mut(cur_idx) {
            *v = true;
        }
        let mut stack = vec![cur_idx];
        while let Some(u) = stack.pop() {
            let Some(info) = units.get(u) else { continue };
            for (key, exported) in &info.imports {
                if u != cur_idx && !exported && !same[u] {
                    continue;
                }
                let Some(&v) = keys.get(key.as_str()) else { continue };
                if v < n && !vis[v] {
                    vis[v] = true;
                    stack.push(v);
                }
            }
        }
        ModuleVisibility { active: true, cur, visible: vis, same }
    }

    /// True if declaration `d` was merged into the main unit (unit 0) by
    /// cross-unit deduplication (spec/modules.md §6), meaning the main
    /// unit saw the declaration in its own text too.
    pub fn is_merged_into_main(&self, d: DeclId) -> bool {
        self.units.first().is_some_and(|u| u.saw_again(d.index()))
    }

    /// Per unit: true if the unit is a header unit reached from the main
    /// unit (unit 0) through header-unit imports alone, without passing
    /// through any imported named-module unit. A header unit reached only
    /// through an imported named-module unit has its internal-linkage
    /// dynamic initializers run by that named module's `_ZGIW` instead of
    /// this unit (WP-4143, WP-4165).
    pub fn main_header_units(&self) -> Vec<bool> {
        let n = self.units.len();
        let mut reachable = vec![false; n];
        if n <= 1 {
            return reachable;
        }
        let mut stack = vec![0usize];
        while let Some(cur) = stack.pop() {
            for (k, _) in &self.units[cur].imports {
                let Some(v) = self.unit_by_key(k) else { continue };
                let vi = usize::from(v);
                if vi != 0 && vi < n && !reachable[vi] && self.units[vi].kind == UnitKind::Header {
                    reachable[vi] = true;
                    stack.push(vi);
                }
            }
        }
        reachable
    }

    /// Heap bytes.
    pub fn heap_bytes(&self) -> usize {
        self.points.capacity() * size_of::<(u32, Owner)>()
            + self.explicit_defs.capacity() * size_of::<(DeclId, u16)>()
            + self.units.iter().map(|u| u.merged.capacity() * 8).sum::<usize>()
    }
}

impl crate::Ast {
    /// True if enumeration `en` is a scoped enumeration (`enum class` /
    /// `enum struct`).
    #[inline]
    pub fn is_scoped_enum(&self, en: DeclId) -> bool {
        let def = self.definition(en).unwrap_or(en);
        self.decls.enumeration(def).is_some_and(crate::decl::EnumData::is_scoped)
    }

    /// Precomputes module visibility for the finished translation unit (unit 0).
    /// Allocates nothing when `!self.modules.active`.
    pub fn module_visibility(&self) -> ModuleVisibility {
        self.modules.visibility_for_unit(0)
    }

    /// The namespace-scope declaration whose owner decides whether `raw` is
    /// module-visible: `raw` itself, or the enumeration of an unscoped
    /// enumerator; `None` for anything not at namespace scope (a scoped
    /// enumerator included) and namespaces (spec/modules.md §5).
    #[inline]
    pub fn module_scope_decl(&self, raw: DeclId) -> Option<DeclId> {
        use crate::decl::{DeclFlags, DeclKind};
        let mut d = raw;
        let n = self.decls.get(d);
        let purview_shadow = n.kind() == DeclKind::UsingShadow && self.modules.owner(raw).purview;
        let implicit = n.has(DeclFlags::IMPLICIT) && !purview_shadow;
        if n.kind() == DeclKind::Namespace || implicit || !n.loc().is_valid() {
            return None;
        }
        let mut c = n.ctx()?;
        loop {
            match self.decls.get(c).kind() {
                DeclKind::LinkageSpec | DeclKind::Export => c = self.decls.get(c).ctx()?,
                DeclKind::Namespace | DeclKind::TranslationUnit => return Some(d),
                DeclKind::Enum if d == raw && self.is_scoped_enum(c) => return None,
                DeclKind::Enum if d == raw => {
                    d = c;
                    c = self.decls.get(c).ctx()?;
                }
                _ => return None,
            }
        }
    }

    /// True if declaration `d` (with module owner `o`) is visible from unit
    /// `cur` given precomputed `visible` and `same`-module unit flags
    /// (spec/modules.md §5–§6).
    #[inline]
    pub fn module_visible_owner(
        &self,
        d: DeclId,
        o: Owner,
        cur: u16,
        visible: &[bool],
        same: &[bool],
    ) -> bool {
        let mt = &self.modules;
        if o.unit == cur {
            return true;
        }
        if mt.units.get(usize::from(cur)).is_some_and(|u| u.saw_again(d.index())) {
            return true;
        }
        let u = usize::from(o.unit);
        if !visible.get(u).copied().unwrap_or(false) {
            return false;
        }
        let Some(info) = mt.units.get(u) else { return true };
        if !info.kind.is_named() {
            return true;
        }
        if !o.purview {
            return false;
        }
        same.get(u).copied().unwrap_or(false)
            || self.decl_is_exported(d, o)
            || self.entity_is_exported(d)
    }

    /// Whether the declaration `d` with owner `o` is exported
    /// ([module.interface]/2): written in an `export` and inhabiting a
    /// namespace scope. A friend declaration inhabits its class, so it
    /// exports nothing, although an owner is kept for every declaration
    /// made while an `export` is open, an instantiated friend's too
    /// (WP-6408).
    #[inline]
    pub fn decl_is_exported(&self, d: DeclId, o: Owner) -> bool {
        o.exported && !crate::ns_lookup::is_friend_decl(self, d)
    }

    /// Whether `d`'s entity was exported by a declaration at namespace
    /// scope ([module.interface]/2, /6). Neither a block-scope `extern`
    /// inside an exported function body nor a friend declaration in an
    /// exported class itself exports the entity it names.
    #[inline]
    pub fn entity_is_exported(&self, d: DeclId) -> bool {
        let first = self.first(d);
        let exporting =
            |r| !self.is_block_scope_extern(r) && self.decl_is_exported(r, self.modules.owner(r));
        if !self.is_block_scope_extern(first) && !crate::ns_lookup::is_friend_decl(self, first) {
            return exporting(first);
        }
        self.redecls_of(first).any(exporting)
    }

    /// `raw` when `is_visible(raw)` holds, else a visible redeclaration of its
    /// entity (matching `Sema::module_visible_redecl` and clang
    /// `LookupResult::getAcceptableDecl`). `None` when no redeclaration is
    /// visible.
    #[inline]
    pub fn module_visible_redecl_with(
        &self,
        raw: DeclId,
        is_visible: impl Fn(DeclId) -> bool,
    ) -> Option<DeclId> {
        if is_visible(raw) {
            return Some(raw);
        }
        if let Some(pattern) = self.template_info(raw).and_then(|t| t.pattern) {
            return self
                .redecls_of(pattern)
                .filter_map(|p| self.described_template(p))
                .find(|&t| t != raw && is_visible(t));
        }
        self.redecls_of(raw).find(|&x| x != raw && !self.is_block_scope_extern(x) && is_visible(x))
    }

    /// True if `raw` is an unscoped enumerator whose enumeration is named by
    /// a visible `UsingShadow` in namespace `ns` (for example, `export using
    /// ::En;` re-exporting a global-module-fragment unscoped enumeration into
    /// the global namespace, matching clang 22 and GCC; WP-4300).
    #[inline]
    pub fn is_exported_unscoped_enumerator_in_edges<E: crate::lookup::LookupEdgeProvider>(
        &self,
        edges: &E,
        ns: DeclId,
        raw: DeclId,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
    ) -> bool {
        use crate::decl::DeclKind;
        if self.decls.get(raw).kind() != DeclKind::EnumConstant {
            return false;
        }
        let Some(en) = self.decls.get(raw).ctx() else { return false };
        let en_node = self.decls.get(en);
        if en_node.kind() != DeclKind::Enum || self.is_scoped_enum(en) || en_node.name().is_empty()
        {
            return false;
        }
        let en_first = self.first(en);
        let holder = self.primary_context(self.redecl_context(ns));
        edges.local_ordinary(holder, en_node.name()).any(|cand| {
            self.decls.get(cand).kind() == DeclKind::UsingShadow
                && self.decls.hidden_shadow(cand).is_none()
                && self.first(self.strip_shadow(cand)) == en_first
                && visible(cand).is_some()
        })
    }

    /// `raw` when it is visible under `vis`, else a visible redeclaration of
    /// its entity. Fast-paths to `Some(raw)` when modules are inactive.
    #[inline]
    pub fn module_visible_redecl(&self, raw: DeclId, vis: &ModuleVisibility) -> Option<DeclId> {
        if !vis.active {
            return Some(raw);
        }
        self.module_visible_redecl_with(raw, |cand| {
            let Some(d) = self.module_scope_decl(cand) else { return true };
            self.module_visible_owner(d, self.modules.owner(d), vis.cur, &vis.visible, &vis.same)
        })
    }

    /// The named module `d` is attached to ([module.unit]/7): its owner's
    /// module when declared in a purview, unless inside a linkage
    /// specification (`extern "C++"` attaches to the global module). The
    /// walk follows lexical contexts: a namespace first opened in the
    /// purview and reopened inside `extern "C++"` attaches what that
    /// reopening declares to the global module.
    ///
    /// A closure type created while substituting a template (for example a
    /// default template argument of an imported module template instantiated
    /// by another translation unit) is allocated under the consumer's `Owner`,
    /// not the defining module's. Its enclosing non-TU declaration context
    /// carries the purview owner where the closure belongs, so closures in a
    /// named-module namespace inherit that module's attachment (`W<mod>`) and
    /// global-module closures stay unattached even when instantiated inside
    /// another named module.
    pub fn module_attachment(&self, d: DeclId) -> Option<&str> {
        use crate::decl::DeclKind;
        let owner_decl = if self.closure_lambda(d).is_some() {
            match self.decls.get(d).ctx() {
                Some(ctx) if self.decls.get(ctx).kind() != DeclKind::TranslationUnit => ctx,
                _ => d,
            }
        } else {
            d
        };
        let m = self.modules.purview_module(owner_decl)?;
        // [module.unit]/7: a declaration within a linkage-specification
        // (at any depth: a member of a class or a local class in one)
        // is attached to the global module. Walk lexical contexts so an
        // out-of-line definition is judged by where it is written.
        let mut c = self.decls.lexical_ctx(d);
        while let Some(x) = c {
            if self.decls.get(x).kind() == DeclKind::LinkageSpec {
                return None;
            }
            c = self.decls.lexical_ctx(x);
        }
        Some(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_change_points() {
        let mut t = ModuleTable::default();
        let a = Owner { unit: 1, purview: true, exported: false };
        let b = Owner { unit: 1, purview: true, exported: true };
        t.set_owner_from(DeclId::new(10), a);
        t.set_owner_from(DeclId::new(20), b);
        t.set_owner_from(DeclId::new(30), a);
        assert_eq!(t.owner(DeclId::new(5)), Owner::default());
        assert_eq!(t.owner(DeclId::new(10)), a);
        assert_eq!(t.owner(DeclId::new(25)), b);
        assert_eq!(t.owner(DeclId::new(31)), a);
        // A change at the same index replaces the previous one.
        t.set_owner_from(DeclId::new(30), b);
        assert_eq!(t.owner(DeclId::new(31)), b);
    }

    #[test]
    fn private_fragment_extends_to_the_end_of_its_unit() {
        let mut t = ModuleTable::default();
        t.units.push(UnitInfo::default());
        t.units.push(UnitInfo { private_from: Some(12), ..UnitInfo::default() });
        let m = Owner { unit: 1, purview: true, exported: false };
        t.set_owner_from(DeclId::new(10), m);
        // An import inside the fragment: the other unit's own declarations.
        t.set_owner_from(DeclId::new(14), Owner { unit: 0, ..m });
        t.set_owner_from(DeclId::new(16), m);
        let at = |i| t.private_unit(DeclId::new(i));
        assert_eq!([11, 12, 13, 14, 16].map(at), [None, Some(1), Some(1), None, Some(1)]);
        // The main unit saw 12 in its own text too.
        t.units[0].merged.push((12, 13));
        assert_eq!([12, 13].map(|i| t.private_unit(DeclId::new(i))), [None, Some(1)]);
    }

    #[test]
    fn main_header_units_reachability() {
        let mut empty = ModuleTable::default();
        assert!(empty.main_header_units().is_empty());
        empty.units.push(UnitInfo::default());
        assert_eq!(empty.main_header_units(), vec![false]);

        // Graph:
        //   unit 0 (main) -> imports "h_dir", "m"
        //   unit 1 ("h_dir", Header) -> imports "h_chain", "h_diamond"
        //   unit 2 ("h_chain", Header) -> imports "h_dir" (cycle)
        //   unit 3 ("m", Interface) -> imports "h_mod_only", "h_diamond"
        //   unit 4 ("h_mod_only", Header) -> imports "h_mod_sub"
        //   unit 5 ("h_mod_sub", Header)
        //   unit 6 ("h_diamond", Header)
        let t = ModuleTable {
            units: vec![
                UnitInfo {
                    kind: UnitKind::NonModule,
                    imports: vec![("\"h_dir".into(), false), ("m".into(), false)],
                    ..UnitInfo::default()
                },
                UnitInfo {
                    key: "\"h_dir".into(),
                    kind: UnitKind::Header,
                    imports: vec![("\"h_chain".into(), true), ("\"h_diamond".into(), false)],
                    ..UnitInfo::default()
                },
                UnitInfo {
                    key: "\"h_chain".into(),
                    kind: UnitKind::Header,
                    imports: vec![("\"h_dir".into(), false)],
                    ..UnitInfo::default()
                },
                UnitInfo {
                    key: "m".into(),
                    kind: UnitKind::Interface,
                    module: Some("m".into()),
                    imports: vec![("\"h_mod_only".into(), true), ("\"h_diamond".into(), true)],
                    ..UnitInfo::default()
                },
                UnitInfo {
                    key: "\"h_mod_only".into(),
                    kind: UnitKind::Header,
                    imports: vec![("\"h_mod_sub".into(), true)],
                    ..UnitInfo::default()
                },
                UnitInfo {
                    key: "\"h_mod_sub".into(),
                    kind: UnitKind::Header,
                    ..UnitInfo::default()
                },
                UnitInfo {
                    key: "\"h_diamond".into(),
                    kind: UnitKind::Header,
                    ..UnitInfo::default()
                },
            ],
            active: true,
            ..ModuleTable::default()
        };
        assert_eq!(
            t.main_header_units(),
            vec![
                false, // 0: main
                true,  // 1: h_dir (direct header import)
                true,  // 2: h_chain (transitive through h_dir)
                false, // 3: m (named module)
                false, // 4: h_mod_only (only through named module m)
                false, // 5: h_mod_sub (only through h_mod_only via m)
                true,  // 6: h_diamond (reached through h_dir as well as m)
            ]
        );
    }

    #[test]
    fn closure_module_attachment_follows_enclosing_context() {
        use crate::decl::{DeclFlags, LinkageLang};
        use crate::lambda::LambdaData;
        use crate::names::DeclName;
        use crate::{Ast, DeclHead};
        use kiln_source::Loc;

        let mut ast = Ast::new(
            std::sync::Arc::new(kiln_lex::Interner::new()),
            crate::types::TypeContext::default(),
        );
        let tu = ast.tu;
        ast.modules.active = true;
        ast.modules.units = vec![
            UnitInfo {
                key: String::new(),
                kind: UnitKind::Interface,
                module: Some("m2".into()),
                ..UnitInfo::default()
            },
            UnitInfo {
                key: "m".into(),
                kind: UnitKind::Interface,
                module: Some("m".into()),
                ..UnitInfo::default()
            },
        ];

        // Imported module `m` purview declarations.
        let imported_owner = Owner { unit: 1, purview: true, exported: true };
        let next = ast.decls.next_id();
        ast.modules.set_owner_from(next, imported_owner);
        let n_sym = ast.symbols().intern("N");
        let ns_imported = ast.builder().namespace(
            DeclHead::new(tu, DeclName::ident(n_sym), Loc::INVALID),
            false,
            None,
        );
        let ls_imported = ast.builder().linkage_spec(ns_imported, LinkageLang::Cxx, Loc::INVALID);
        let ns_extern_cxx = ast.builder().namespace(
            DeclHead::new(ls_imported, DeclName::ident(n_sym), Loc::INVALID),
            false,
            Some(ns_imported),
        );

        // Imported module `m` global module fragment namespace.
        let gmf_owner = Owner { unit: 1, purview: false, exported: false };
        let next = ast.decls.next_id();
        ast.modules.set_owner_from(next, gmf_owner);
        let ns_gmf = ast.builder().namespace(
            DeclHead::new(tu, DeclName::ident(n_sym), Loc::INVALID),
            false,
            Some(ns_extern_cxx),
        );

        // Current unit `m2` (unit 0) purview declarations.
        let current_owner = Owner { unit: 0, purview: true, exported: true };
        let next = ast.decls.next_id();
        ast.modules.set_owner_from(next, current_owner);
        let ns_current = ast.builder().namespace(
            DeclHead::new(tu, DeclName::ident(n_sym), Loc::INVALID),
            false,
            Some(ns_gmf),
        );

        let make_closure = |ast: &mut Ast, ctx: DeclId| {
            let h = DeclHead::new(ctx, DeclName::EMPTY, Loc::INVALID).flags(DeclFlags::IMPLICIT);
            let c = ast.builder().closure_record(h, false);
            let id = ast.exprs.lambdas.push(LambdaData::new(c, Loc::INVALID));
            ast.decls.set_closure(c, id);
            c
        };

        // Closures allocated while unit 0 (`m2` purview) is active:
        let c_in_imported = make_closure(&mut ast, ns_imported);
        let c_in_linkage = make_closure(&mut ast, ls_imported);
        let c_in_extern_cxx_ns = make_closure(&mut ast, ns_extern_cxx);
        let c_in_gmf = make_closure(&mut ast, ns_gmf);
        let c_in_current = make_closure(&mut ast, ns_current);
        let c_at_tu = make_closure(&mut ast, tu);

        assert_eq!(ast.module_attachment(c_in_imported), Some("m"));
        assert_eq!(ast.module_attachment(c_in_linkage), None);
        assert_eq!(ast.module_attachment(c_in_extern_cxx_ns), None);
        assert_eq!(ast.module_attachment(c_in_gmf), None);
        assert_eq!(ast.module_attachment(c_in_current), Some("m2"));
        assert_eq!(ast.module_attachment(c_at_tu), Some("m2"));

        // Closures allocated while unit 0 is a non-module TU (`purview: false`):
        let non_mod_owner = Owner { unit: 0, purview: false, exported: false };
        let next = ast.decls.next_id();
        ast.modules.set_owner_from(next, non_mod_owner);
        let ns_consumer = ast.builder().namespace(
            DeclHead::new(tu, DeclName::ident(n_sym), Loc::INVALID),
            false,
            Some(ns_current),
        );
        let consumer_in_imported = make_closure(&mut ast, ns_imported);
        let consumer_in_linkage = make_closure(&mut ast, ls_imported);
        let consumer_in_local = make_closure(&mut ast, ns_consumer);
        let consumer_at_tu = make_closure(&mut ast, tu);

        assert_eq!(ast.module_attachment(consumer_in_imported), Some("m"));
        assert_eq!(ast.module_attachment(consumer_in_linkage), None);
        assert_eq!(ast.module_attachment(consumer_in_local), None);
        assert_eq!(ast.module_attachment(consumer_at_tu), None);
    }
}
