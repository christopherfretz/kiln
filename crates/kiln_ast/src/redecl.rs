//! Redeclaration groups (spec/ast.md §4.4).
#![warn(missing_docs)]

use crate::ids::{DeclId, RawId, RedeclGroupId};
use crate::journal::Journal;
use crate::mem::{HeapSize, MemReport, MemRow};
use crate::slot::AlreadySet;

/// One entity's declarations: shared by all of them (12 bytes).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct RedeclGroup {
    /// The first declaration (types and template keys refer to it).
    pub first: DeclId,
    /// The latest declaration (what lookup returns).
    pub latest: DeclId,
    /// The definition, once seen (what codegen emits).
    pub definition: Option<DeclId>,
}

/// All redeclaration groups. Index 0 is a dummy.
#[derive(Debug, kiln_snap::Snap)]
pub struct RedeclTable {
    groups: Vec<RedeclGroup>,
    /// The declaration that stopped being its group's latest, at every
    /// [`RedeclTable::push_redecl`] (WP-658; see [`Journal`]).
    pub journal: Journal<DeclId>,
    /// How many definitions were recorded ([`RedeclTable::defined`]).
    /// Not in a snapshot: only a difference within one parse is read.
    #[snap(skip)]
    defined: u32,
}

impl Default for RedeclTable {
    fn default() -> Self {
        let d = DeclId::new(DeclId::MAX_INDEX);
        Self {
            groups: vec![RedeclGroup { first: d, latest: d, definition: None }],
            journal: Journal::default(),
            defined: 0,
        }
    }
}

impl RedeclTable {
    /// The largest index (the snapshot range check).
    pub(crate) fn max_index(&self) -> usize {
        self.groups.len().saturating_sub(1)
    }

    /// A table holding only the dummy.
    pub fn new() -> Self {
        Self::default()
    }

    /// A new group whose first (and latest) declaration is `first`.
    pub fn new_group(&mut self, first: DeclId) -> RedeclGroupId {
        let id = RedeclGroupId::new(self.groups.len() as u32);
        self.groups.push(RedeclGroup { first, latest: first, definition: None });
        id
    }

    /// The group `g`.
    pub fn get(&self, g: RedeclGroupId) -> &RedeclGroup {
        &self.groups[g.index() as usize]
    }

    /// Records `d` as the latest declaration of `g`.
    pub fn push_redecl(&mut self, g: RedeclGroupId, d: DeclId) {
        let grp = &mut self.groups[g.index() as usize];
        self.journal.push(grp.latest);
        grp.latest = d;
    }

    /// Records `d` as the definition of `g` (once; a second definition is
    /// an ODR violation sema diagnoses, [basic.def.odr]/1).
    pub fn set_definition(&mut self, g: RedeclGroupId, d: DeclId) -> Result<(), AlreadySet> {
        let grp = &mut self.groups[g.index() as usize];
        if let Some(old) = grp.definition {
            return Err(AlreadySet { slot: "RedeclGroup.definition", existing: old.raw() });
        }
        grp.definition = Some(d);
        self.defined += 1;
        Ok(())
    }

    /// How many times a class, an enumeration, a function or a variable got
    /// its definition so far: it moves with every one, also one of an
    /// entity declared long before.
    pub fn defined(&self) -> u32 {
        self.defined
    }

    /// Makes `d` the definition of `g` in place of an earlier one,
    /// returning that one (a C GNU89 `extern inline` definition a later
    /// definition replaces; clang `canRedefineFunction`).
    pub fn replace_definition(&mut self, g: RedeclGroupId, d: DeclId) -> Option<DeclId> {
        self.groups[g.index() as usize].definition.replace(d)
    }

    /// The number of groups.
    pub fn len(&self) -> usize {
        self.groups.len() - 1
    }

    /// True if there are no groups.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn live_bytes(&self) -> u64 {
        crate::mem::VecDims::of("groups", &self.groups).live_bytes()
    }
}

impl HeapSize for RedeclTable {
    fn heap_bytes(&self) -> MemReport {
        let mut r = MemReport::new();
        r.push(MemRow::of_vec("groups", &self.groups));
        r
    }
}
