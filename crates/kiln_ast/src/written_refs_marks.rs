//! Lookup-time marks (spec/ast.md §18.17, WP-3918): for each row of the
//! written-reference table, the number of declarations in the unit when
//! kiln ran the lookup that made it, a bit for a block-scope
//! using-directive visible there, and for a per-specialization row the
//! number when its instantiation ran argument-dependent lookup; plus the
//! unit's using-directives in declaration order.
//!
//! Opt-in under the table (`-fkiln-written-ref-marks`): off, nothing here
//! allocates and the recording site tests one bool. The marks are taken
//! by sema where the lookup runs (`kiln_sema::written_marks`); this module
//! is the storage, the read API, the dump fields and the memory row.

use std::fmt::Write as _;

use kiln_source::{Loc, SourceManager};

use super::{SpecRefId, WrittenRefId, WrittenRefs};
use crate::ids::DeclId;
use crate::mem::MemRow;

/// A stored mark's bit: a block-scope using-directive was visible where
/// the lookup ran (§18.17.2).
pub const MARK_BLOCK_DIRECTIVE_VISIBLE: u32 = 1 << 31;
/// The value bits of a stored mark.
const MARK_VALUE: u32 = !MARK_BLOCK_DIRECTIVE_VISIBLE;
/// The stored value of a row with no lookup-time mark.
pub const MARK_NO_CONTEXT: u32 = MARK_VALUE;
/// The stored value of a row merged from a module image.
pub const MARK_IMPORTED: u32 = MARK_VALUE - 1;
/// The largest declaration count a mark can hold.
pub const MARK_MAX: u32 = MARK_VALUE - 2;

/// The lookup-time mark of a row (spec/ast.md §18.17.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LookupMark {
    /// The lookup ran when the unit held `decls` declarations: a
    /// declaration `d` existed then exactly when `d.index() <= decls`.
    /// `block_directive` is [`MARK_BLOCK_DIRECTIVE_VISIBLE`].
    At { decls: u32, block_directive: bool },
    /// The row was made without a lookup, or without a lookup-time mark
    /// (a client answers `NoContext`).
    NoContext,
    /// The row came from a module image: its marks index the exporting
    /// unit's declarations (a client answers `Imported`).
    Imported,
}

impl LookupMark {
    /// The mark of the stored word `w`.
    pub fn decode(w: u32) -> LookupMark {
        match w & MARK_VALUE {
            MARK_NO_CONTEXT => LookupMark::NoContext,
            MARK_IMPORTED => LookupMark::Imported,
            v => {
                LookupMark::At { decls: v, block_directive: w & MARK_BLOCK_DIRECTIVE_VISIBLE != 0 }
            }
        }
    }

    /// The stored word of a lookup that ran with `decls` declarations
    /// (clamped to [`MARK_MAX`]: no unit gets near it) and `block`.
    pub fn encode(decls: usize, block: bool) -> u32 {
        let v = u32::try_from(decls).unwrap_or(MARK_MAX).min(MARK_MAX);
        if block { v | MARK_BLOCK_DIRECTIVE_VISIBLE } else { v }
    }

    /// The declaration count, when there is one.
    pub fn decls(self) -> Option<u32> {
        match self {
            LookupMark::At { decls, .. } => Some(decls),
            _ => None,
        }
    }
}

/// One using-directive of the unit (spec/ast.md §18.17.3; 8 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefDirective {
    /// The `UsingDirective` declaration. Its mark is `decl.index()`: it is
    /// admitted at a lookup-time mark `m` exactly when `decl.index() <= m`.
    pub decl: DeclId,
    /// The scope it is in: the namespace (the translation unit for the
    /// global one) for a namespace-scope directive; for a block-scope one
    /// ([`RefDirective::block`]) the innermost function, lambda or other
    /// declaration whose body holds the block.
    pub scope: DeclId,
}

/// The marks of [`WrittenRefs`] (spec/ast.md §18.17).
#[derive(Clone, Debug, Default)]
pub(super) struct MarkTable {
    /// The sub-switch; effective only while the table is on.
    pub(super) on: bool,
    /// One word per main entry while on (`rows.len() == entries.len()`).
    pub(super) rows: Vec<u32>,
    /// One word per per-specialization row while on: the instantiation's
    /// argument-dependent lookup mark, [`MARK_NO_CONTEXT`] when it ran no
    /// argument-dependent lookup.
    pub(super) spec_rows: Vec<u32>,
    /// The unit's using-directives in declaration order, built when the
    /// parse ends ([`crate::Ast::build_ref_directives`]).
    pub(super) directives: Vec<RefDirective>,
    /// Which of `directives` are block-scope ones (a bit per directive).
    pub(super) block: Vec<u64>,
    /// The declarations an instantiation made, as runs of indices: run
    /// `(lo, hi)` holds the declarations `d` with `lo < d.index() <= hi`
    /// (declaration counts when an outermost instantiation began and
    /// ended), in order. The dump's printer skips them (§18.17.4).
    pub(super) inst_decls: Vec<(u32, u32)>,
    /// The declaration count when the open outermost instantiation began.
    pub(super) inst_start: u32,
    /// The declaration count when recording of `inst_decls` began: the
    /// declarations at or below it (a prefix restored without marks) are
    /// judged by their contexts instead.
    pub(super) runs_from: u32,
}

/// [`WrittenRefs::marks_section`]: whether the producer recorded marks,
/// the main and per-specialization columns, and the instantiation runs.
pub(super) type MarksSection = (bool, Vec<u32>, Vec<u32>, Vec<(u32, u32)>);

impl WrittenRefs {
    /// True when lookup-time marks are recorded: the sub-switch is on and
    /// so is the table.
    #[inline]
    pub fn marks_on(&self) -> bool {
        self.on && self.marks.on
    }

    /// Turns the sub-switch on or off (effective only while the table is
    /// on). Rows the table already holds without a mark get
    /// [`LookupMark::NoContext`].
    pub fn set_marks_on(&mut self, on: bool) {
        self.marks.on = on;
        if on {
            self.fill_marks();
        } else {
            self.marks = MarkTable::default();
        }
    }

    /// Pads the mark columns to the rows (a restored prefix recorded
    /// without marks).
    pub(super) fn fill_marks(&mut self) {
        if self.marks.on {
            self.marks.rows.resize(self.entries.len(), MARK_NO_CONTEXT);
            self.marks.spec_rows.resize(self.specs.len(), MARK_NO_CONTEXT);
        }
    }

    /// An outermost instantiation begins with `decls` declarations
    /// ([`crate::Ast::begin_instantiation`]).
    pub fn begin_inst_decls(&mut self, decls: usize) {
        if self.marks_on() {
            self.marks.inst_start = u32::try_from(decls).unwrap_or(u32::MAX);
        }
    }

    /// The outermost instantiation ends with `decls` declarations: the
    /// ones it made join [`MarkTable::inst_decls`].
    pub fn end_inst_decls(&mut self, decls: usize) {
        if !self.marks_on() {
            return;
        }
        let (lo, hi) = (self.marks.inst_start, u32::try_from(decls).unwrap_or(u32::MAX));
        if hi <= lo {
            return;
        }
        match self.marks.inst_decls.last_mut() {
            Some(last) if last.1 == lo => last.1 = hi,
            _ => self.marks.inst_decls.push((lo, hi)),
        }
    }

    /// Marks were just turned on with `decls` declarations: the runs
    /// cover only the later ones ([`MarkTable::runs_from`]).
    pub fn set_runs_from(&mut self, decls: usize) {
        if self.marks_on() {
            self.marks.runs_from = u32::try_from(decls).unwrap_or(u32::MAX);
        }
    }

    /// True when `d` is in a recorded run (an instantiation made it).
    fn in_inst_run(&self, d: DeclId) -> bool {
        let i = d.index();
        let k = self.marks.inst_decls.partition_point(|r| r.1 < i);
        self.marks.inst_decls.get(k).is_some_and(|r| r.0 < i)
    }

    /// The new entry's stored mark `w` (the caller pushed the entry).
    pub(super) fn push_mark(&mut self, w: u32) {
        if self.marks.on {
            self.marks.rows.push(w);
        }
    }

    /// A new per-specialization row was pushed.
    pub(super) fn push_spec_mark(&mut self) {
        if self.marks.on {
            self.marks.spec_rows.push(MARK_NO_CONTEXT);
        }
    }

    /// Drops the marks of the entries from `n` on.
    pub(super) fn truncate_marks(&mut self, n: usize) {
        self.marks.rows.truncate(n);
    }

    /// The lookup-time mark of entry `id` (spec/ast.md §18.17.1):
    /// `NoContext` when marks are off.
    pub fn mark_of(&self, id: WrittenRefId) -> LookupMark {
        self.marks.rows.get(id.index()).map_or(LookupMark::NoContext, |&w| LookupMark::decode(w))
    }

    /// Sets the stored mark of entry `id` (sema's explicit sites; nothing
    /// when marks are off).
    pub fn set_mark(&mut self, id: WrittenRefId, w: u32) {
        if id.index() < self.marks.rows.len() {
            self.wrote(id);
            self.marks.rows[id.index()] = w;
        }
    }

    /// Copies the stored lookup-time mark of `from` onto `to` (used when two
    /// entries share one lookup at the same token, e.g. a destructor `Member`
    /// row and its written destructor `Type` row, WP-4668).
    pub fn copy_mark(&mut self, from: WrittenRefId, to: WrittenRefId) {
        if let Some(&w) = self.marks.rows.get(from.index())
            && to.index() < self.marks.rows.len()
        {
            self.wrote(to);
            self.marks.rows[to.index()] = w;
        }
    }

    /// The instantiation's argument-dependent lookup mark of
    /// per-specialization row `id` (spec/ast.md §18.17.1 case (b)):
    /// `NoContext` when it ran none, or marks are off.
    pub fn spec_mark_of(&self, id: SpecRefId) -> LookupMark {
        self.marks
            .spec_rows
            .get(id.index())
            .map_or(LookupMark::NoContext, |&w| LookupMark::decode(w))
    }

    /// Sets the argument-dependent lookup mark of per-specialization row
    /// `id` (nothing when marks are off).
    pub fn set_spec_mark(&mut self, id: SpecRefId, w: u32) {
        if id.index() < self.marks.spec_rows.len() {
            self.wrote_spec(id.index());
            self.marks.spec_rows[id.index()] = w & MARK_VALUE;
        }
    }

    /// The number of entries whose mark is [`LookupMark::NoContext`] and
    /// [`LookupMark::Imported`] (both 0 when marks are off).
    pub fn mark_counts(&self) -> (usize, usize) {
        let mut none = 0;
        let mut imported = 0;
        for &w in &self.marks.rows {
            match w & MARK_VALUE {
                MARK_NO_CONTEXT => none += 1,
                MARK_IMPORTED => imported += 1,
                _ => {}
            }
        }
        (none, imported)
    }

    /// The unit's using-directives in declaration order (spec/ast.md
    /// §18.17.3), once the parse has ended; empty when marks are off.
    pub fn directives(&self) -> &[RefDirective] {
        &self.marks.directives
    }

    /// Whether directive `i` of [`directives`](Self::directives) is a
    /// block-scope one.
    pub fn directive_is_block(&self, i: usize) -> bool {
        self.marks.block.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 != 0)
    }

    /// The directives admitted at lookup-time mark `decls`: a prefix of
    /// [`directives`](Self::directives).
    pub fn directives_at(&self, decls: u32) -> &[RefDirective] {
        let n = self.marks.directives.partition_point(|d| d.decl.index() <= decls);
        &self.marks.directives[..n]
    }

    /// Replaces the directive index (built from the declaration arena).
    pub(crate) fn set_directives(&mut self, dirs: Vec<(RefDirective, bool)>) {
        self.marks.block = vec![0; dirs.len().div_ceil(64)];
        for (i, &(_, b)) in dirs.iter().enumerate() {
            if b {
                self.marks.block[i / 64] |= 1 << (i % 64);
            }
        }
        self.marks.directives = dirs.into_iter().map(|(d, _)| d).collect();
    }

    /// The bytes (live, reserved) of the marks.
    fn marks_mem(&self) -> (u64, u64) {
        let w = size_of::<u32>() as u64;
        let d = size_of::<RefDirective>() as u64;
        let b = size_of::<u64>() as u64;
        let m = &self.marks;
        let run = size_of::<(u32, u32)>() as u64;
        let live = (m.rows.len() + m.spec_rows.len()) as u64 * w
            + m.directives.len() as u64 * d
            + m.block.len() as u64 * b
            + m.inst_decls.len() as u64 * run;
        let reserved = (m.rows.capacity() + m.spec_rows.capacity()) as u64 * w
            + m.directives.capacity() as u64 * d
            + m.block.capacity() as u64 * b
            + m.inst_decls.capacity() as u64 * run;
        (live, reserved)
    }

    /// The memory row `written_refs.marks` (count: main rows), only when
    /// marks are recorded. Its bytes are not in the `written_refs` row.
    pub fn marks_mem_row(&self) -> Option<MemRow> {
        if !self.marks_on() {
            return None;
        }
        let (live, reserved) = self.marks_mem();
        Some(MemRow::new("written_refs.marks", self.marks.rows.len() as u64, live, reserved))
    }

    /// The snapshot form of the marks: whether the producer recorded them,
    /// the two columns, and the runs of declarations instantiations made.
    pub(super) fn marks_section(&self) -> MarksSection {
        if self.marks_on() {
            let m = &self.marks;
            (true, m.rows.clone(), m.spec_rows.clone(), m.inst_decls.clone())
        } else {
            (false, Vec::new(), Vec::new(), Vec::new())
        }
    }

    /// Restores the marks of a section (the table's rows restored first):
    /// the producer recorded them (`on`) with these columns. The
    /// restoring compilation then sets its own sub-switch
    /// ([`set_marks_on`](Self::set_marks_on)).
    ///
    /// # Errors
    /// When the columns do not match the rows.
    pub(super) fn restore_marks(
        &mut self,
        on: bool,
        rows: Vec<u32>,
        spec_rows: Vec<u32>,
        inst_decls: Vec<(u32, u32)>,
    ) -> Result<(), &'static str> {
        let fits = if on {
            rows.len() == self.entries.len() && spec_rows.len() == self.specs.len()
        } else {
            rows.is_empty() && spec_rows.is_empty() && inst_decls.is_empty()
        };
        if !fits {
            return Err("a lookup-time mark column that does not match its rows");
        }
        if inst_decls.iter().any(|r| r.0 >= r.1) || inst_decls.windows(2).any(|w| w[0].1 >= w[1].0)
        {
            return Err("instantiation declaration runs out of order");
        }
        self.marks.on = on;
        self.marks.rows = rows;
        self.marks.spec_rows = spec_rows;
        self.marks.inst_decls = inst_decls;
        Ok(())
    }
}

/// The dump's printer of marks (spec/ast.md §18.17.4): a mark prints as
/// the position of the last declaration written in a source file that it
/// admits, so a golden does not move when kiln creates an implicit
/// declaration.
pub(super) struct MarkPrinter {
    /// Per declaration index, the last written declaration at or below it
    /// (0: none).
    last: Vec<u32>,
    raw: bool,
}

impl MarkPrinter {
    pub(super) fn new(
        t: &WrittenRefs,
        ast: &crate::Ast,
        sm: &SourceManager,
    ) -> Option<MarkPrinter> {
        if !t.marks_on() {
            return None;
        }
        let n = ast.decls.len();
        let mut last = vec![0u32; n + 1];
        let mut cur = 0u32;
        for d in ast.decls.ids() {
            if written_decl(ast, sm, d) {
                cur = d.index();
            }
            last[d.index() as usize] = cur;
        }
        Some(MarkPrinter { last, raw: t.raw_dump })
    }

    /// Writes ` <key>=<mark>` for the stored word `w`, and ` block-udir`
    /// for its bit.
    pub(super) fn write(
        &self,
        key: &str,
        w: u32,
        ast: &crate::Ast,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let _ = write!(out, " {key}=");
        match LookupMark::decode(w) {
            LookupMark::NoContext => out.push_str("none"),
            LookupMark::Imported => out.push_str("imported"),
            LookupMark::At { decls, block_directive } => {
                if self.raw {
                    let _ = write!(out, "#{decls}:");
                }
                let at = self.last.get(decls as usize).or(self.last.last()).copied().unwrap_or(0);
                match DeclId::try_new(at) {
                    Some(d) => {
                        out.push('@');
                        out.push_str(&pos(ast.decls.get(d).loc()));
                    }
                    None => out.push_str("start"),
                }
                if block_directive {
                    out.push_str(" block-udir");
                }
            }
        }
    }
}

impl MarkPrinter {
    /// With `KILN_WREF_RAW`, ` found-decl=#<n>`: the raw index of the
    /// declaration the lookup found (or the entity), so a check can
    /// compare it with the raw mark.
    pub(super) fn write_found(&self, d: Option<DeclId>, out: &mut String) {
        if self.raw
            && let Some(d) = d
        {
            let _ = write!(out, " found-decl=#{}", d.index());
        }
    }
}

/// A declaration written in a source file (not implicit, not made by an
/// instantiation, outside system headers): what a printed mark names.
fn written_decl(ast: &crate::Ast, sm: &SourceManager, d: DeclId) -> bool {
    use crate::decl::DeclFlags;
    let n = ast.decls.get(d);
    if n.has(DeclFlags::IMPLICIT)
        || n.has(DeclFlags::INJECTED)
        || n.ctx().is_some_and(|c| ast.decls.get(c).has(DeclFlags::IMPLICIT))
        || ast.made_by_instantiation(d)
    {
        return false;
    }
    let loc = n.loc();
    #[expect(clippy::disallowed_methods, reason = "position: written-refs mark filter")]
    let has_lc = sm.line_col(sm.spelling_loc(loc)).is_some();
    loc.is_valid() && has_lc && !sm.is_in_system_header(loc)
}

impl WrittenRefs {
    /// The directive index section of the dump (spec/ast.md §18.17.4).
    pub(super) fn dump_directives(
        &self,
        ast: &crate::Ast,
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        if !self.marks_on() {
            return;
        }
        for (i, d) in self.marks.directives.iter().enumerate() {
            out.push_str("using-directive ");
            out.push_str(&pos(ast.decls.get(d.decl).loc()));
            if self.raw_dump {
                let _ = write!(out, " #{}", d.decl.index());
            }
            out.push_str(" -> ");
            match ast.using_target(d.decl) {
                Some(ns) => decl(ns, out),
                None => out.push_str("(unresolved)"),
            }
            if d.scope == ast.tu {
                out.push_str(" in=(tu)");
            } else {
                out.push_str(" in=");
                decl(d.scope, out);
            }
            if self.directive_is_block(i) {
                out.push_str(" block");
            }
            out.push('\n');
        }
        let (none, imported) = self.mark_counts();
        let _ = writeln!(
            out,
            "marks: {} rows, {none} no-context, {imported} imported, {} directives",
            self.marks.rows.len(),
            self.marks.directives.len()
        );
    }
}

impl crate::Ast {
    /// Builds the directive index of the written-reference table
    /// (spec/ast.md §18.17.3) from the declaration arena: every
    /// `UsingDirective` written in the source, in creation order, with its
    /// scope (an instantiation's copy, in an instantiated function body,
    /// is left out). Nothing when marks are off. Run when the parse ends.
    pub fn build_ref_directives(&mut self) {
        if !self.written_refs.marks_on() {
            return;
        }
        let mut v = Vec::new();
        for d in self.decls.ids() {
            let n = self.decls.get(d);
            if n.kind() != crate::decl::DeclKind::UsingDirective {
                continue;
            }
            let Some(ctx) = n.ctx() else { continue };
            if self.made_by_instantiation(d) {
                continue;
            }
            // A directive's semantic context is its namespace, or the
            // function (lambda, block-scope holder) whose body holds it.
            let mut scope = ctx;
            for _ in 0..64 {
                if !self.is_transparent(scope) {
                    break;
                }
                match self.decls.get(scope).ctx() {
                    Some(c) => scope = c,
                    None => break,
                }
            }
            let block = !matches!(
                self.decls.get(scope).kind(),
                crate::decl::DeclKind::Namespace | crate::decl::DeclKind::TranslationUnit
            );
            v.push((RefDirective { decl: d, scope }, block));
        }
        self.written_refs.set_directives(v);
    }

    /// True when an instantiation made `d` (spec/ast.md §18.17.4): it is
    /// itself an implicit specialization or an instantiated member, or,
    /// recorded with marks on, it is in a run of declarations an
    /// outermost instantiation made (an injected friend, a substituted
    /// parameter, a member of an instantiated class).
    /// A declaration of a prefix restored without runs is judged by its
    /// semantic and lexical contexts, up to an explicit or member
    /// specialization (whose body is written).
    fn made_by_instantiation(&self, d: DeclId) -> bool {
        use crate::templates::SpecKind;
        // An explicit specialization, or a later declaration of a member
        // its class's instantiation made (`template<> struct X<int>::Y`).
        // The member the instantiation made (the first declaration) is
        // itself an instantiation: the explicit specialization, written
        // once the class is instantiated, only redeclares it.
        let explicit = |c: DeclId| {
            self.spec_info(c).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
                || (self.first(c) != c
                    && self
                        .member_spec_info(self.first(c))
                        .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization))
        };
        let inst = |c: DeclId| {
            !explicit(c) && (self.instantiated_from(c).is_some() || self.spec_info(c).is_some())
        };
        if inst(d) {
            return true;
        }
        let t = &self.written_refs;
        if d.index() > t.marks.runs_from {
            return t.in_inst_run(d);
        }
        let mut x = Some(d);
        for _ in 0..256 {
            let Some(c) = x else { break };
            if explicit(c) {
                return false;
            }
            if inst(c) || self.decls.lexical_ctx(c).is_some_and(|l| l != c && inst(l)) {
                return true;
            }
            x = self.decls.get(c).ctx();
        }
        false
    }
}
