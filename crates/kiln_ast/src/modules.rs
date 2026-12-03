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

    /// True if declaration `d` was merged into the main unit (unit 0) by
    /// cross-unit deduplication (spec/modules.md §6), meaning the main
    /// unit saw the declaration in its own text too.
    pub fn is_merged_into_main(&self, d: DeclId) -> bool {
        let Some(u) = self.units.first() else { return false };
        let i = d.index();
        let k = u.merged.partition_point(|&(_, hi)| hi <= i);
        u.merged.get(k).is_some_and(|&(lo, _)| lo <= i)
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
    /// The named module `d` is attached to ([module.unit]/7): its owner's
    /// module when declared in a purview, unless inside a linkage
    /// specification (`extern "C++"` attaches to the global module). The
    /// walk follows lexical contexts: a namespace first opened in the
    /// purview and reopened inside `extern "C++"` attaches what that
    /// reopening declares to the global module.
    pub fn module_attachment(&self, d: DeclId) -> Option<&str> {
        use crate::decl::DeclKind;
        let m = self.modules.purview_module(d)?;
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
}
