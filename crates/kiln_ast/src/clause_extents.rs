//! Written extents of clauses (spec/ast.md §27, WP-3703): mem-initializer
//! lists, base-specifier lists, template argument lists, lambda capture lists,
//! and attribute specifiers (including attributes sema drops), together with
//! their list punctuation (`:`, `,`, `<`, `>`, `[`, `]`).
//!
//! Opt-in, like the declaration-extent table (§19): off by default, and when
//! off every recording site is one branch on [`ClauseExtents::is_on`] with
//! zero allocation. When on, the parser records exact raw token locations
//! (`Loc`); the client view `kiln_parse::clause_extent::ClauseExtents` maps
//! them to one-file byte ranges using `kiln_lex::token_range_split` (§21.1).
#![warn(missing_docs)]

use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use crate::Ast;
use crate::decl::CtorInit;
use crate::expr::ExprKind;
use crate::ids::{AttrId, DeclId, ExprId, LambdaId, StmtId};
use crate::mem::MemRow;

/// One written mem-initializer and the `,` after it (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct MemInitItemExtent {
    /// First written token (qualifier, `typename`, `decltype`, splice, or name).
    pub first: Loc,
    /// Last written token (`)`, `}`, or pack `...`).
    pub last: Loc,
    /// The `,` immediately after this mem-initializer, or [`Loc::INVALID`] for the last.
    pub comma: Loc,
}

/// The written ctor-initializer list of a constructor definition.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct MemInitListExtent {
    /// The `:` starting the ctor-initializer.
    pub colon: Loc,
    /// Written mem-initializers in written order (indexed by
    /// `CtorInit::written_index` / `PatternMemInits::inits` index).
    pub items: Box<[MemInitItemExtent]>,
}

/// One written base-specifier and the `,` after it (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct BaseItemExtent {
    /// First written token (attribute, `virtual`, access specifier, or base type).
    pub first: Loc,
    /// Last written token (type's last token, or pack `...`).
    pub last: Loc,
    /// The `,` immediately after this base-specifier, or [`Loc::INVALID`] for the last.
    pub comma: Loc,
}

/// The written base-clause of a class definition.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct BaseClauseExtent {
    /// The `:` starting the base-clause.
    pub colon: Loc,
    /// Written base-specifiers in written order (indexed by `BaseSpec` index).
    pub items: Box<[BaseItemExtent]>,
}

/// One written template-argument and the `,` after it (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TemplateArgItemExtent {
    /// First written token of the argument.
    pub first: Loc,
    /// Last written token of the argument (including pack `...`; for a nested
    /// template-id closed by a split `>>`, the first `>`'s location).
    pub last: Loc,
    /// The `,` immediately after this argument, or [`Loc::INVALID`] for the last.
    pub comma: Loc,
}

/// The written `< ... >` template argument list of one template-id.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TemplateArgListExtent {
    /// Location of the template name token directly preceding `<`, or
    /// [`Loc::INVALID`] when none (e.g. a splice template-id `[:r:]<int>`).
    pub name_loc: Loc,
    /// The `<` token.
    pub langle: Loc,
    /// The `>` token (for a split `>>`, this list's own half).
    pub rangle: Loc,
    /// Written template arguments in source order (default arguments are omitted).
    pub items: Box<[TemplateArgItemExtent]>,
}

/// Index into [`ClauseExtents::template_arg_lists`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct TemplateArgListId(pub u32);

/// One explicitly written lambda capture and the `,` after it (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct LambdaCaptureItemExtent {
    /// First written token (`&`, `*`, `...`, `this`, or identifier).
    pub first: Loc,
    /// Last written token (identifier, `this`, `...`, or initializer's last token).
    pub last: Loc,
    /// The `,` immediately after this capture, or [`Loc::INVALID`] for the last.
    pub comma: Loc,
}

/// The written `[ ... ]` lambda-introducer of a lambda expression.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct LambdaCaptureListExtent {
    /// The `[` token.
    pub lbracket: Loc,
    /// The `]` token.
    pub rbracket: Loc,
    /// The capture-default (`=` or `&`), or [`Loc::INVALID`] if none was written.
    pub default_loc: Loc,
    /// The `,` immediately after the capture-default, or [`Loc::INVALID`].
    pub default_comma: Loc,
    /// Explicitly written captures in source order (implicit captures have no entry).
    pub items: Box<[LambdaCaptureItemExtent]>,
}

/// The syntactic form of an attribute-specifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
#[repr(u8)]
pub enum AttrSpecifierSyntax {
    /// `[[ ... ]]`.
    Cxx11 = 0,
    /// `__attribute__(( ... ))`.
    Gnu = 1,
    /// `__declspec( ... )`.
    Declspec = 2,
    /// `alignas( ... )` / `_Alignas( ... )`.
    Alignas = 3,
}

/// What an attribute-specifier appertains to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum AttrTarget {
    /// Not bound to a specific declaration, statement, base, type, or declarator part
    /// (for example a misplaced or ignored specifier).
    Unknown,
    /// Appertains to declaration `DeclId`.
    Decl(DeclId),
    /// Appertains to statement `StmtId` (`AttributedStmt`, `DeclStmt`, `LabelStmt`, or `GCCAsmStmt`).
    Stmt(StmtId),
    /// Appertains to base-specifier `index` of class definition `DeclId`.
    Base(DeclId, u32),
    /// Appertains to a type-specifier or type-id at `Loc`.
    Type(Loc),
    /// Appertains to a declarator chunk (`*`, `&`, `&&`, `[...]`, `(...)`) at `at`,
    /// optionally belonging to declaration `decl`.
    DeclaratorPart {
        /// The declaration whose declarator holds the chunk, when known.
        decl: Option<DeclId>,
        /// Location of the declarator part (`*`, `&`, `[`, `(`) the attribute follows.
        at: Loc,
    },
}

/// One written attribute inside an attribute-specifier (whether sema kept or dropped it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct AttrItemExtent {
    /// First written token of this attribute (its scope if scoped, else its name / `alignas`).
    pub first: Loc,
    /// Last written token of this attribute (name, closing `)`, or `...`).
    pub last: Loc,
    /// The `,` immediately after this attribute inside its specifier, or [`Loc::INVALID`].
    pub comma: Loc,
    /// The kept [`AttrId`], or `None` when sema dropped the attribute (e.g. an unknown
    /// or ignored attribute).
    pub attr: Option<AttrId>,
}

/// One written attribute-specifier (`[[...]]`, `__attribute__((...))`,
/// `__declspec(...)`, or `alignas(...)`).
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct AttrSpecifierExtent {
    /// Syntactic form.
    pub syntax: AttrSpecifierSyntax,
    /// First token (`[`, `__attribute__`, `__declspec`, or `alignas`).
    pub first: Loc,
    /// Last token (outer `]`, outer `)`, or `)`).
    pub last: Loc,
    /// What this attribute-specifier appertains to.
    pub target: AttrTarget,
    /// Attributes written inside this specifier, in source order (including dropped ones).
    pub items: Box<[AttrItemExtent]>,
}

/// Index into [`ClauseExtents::attr_specifiers`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct AttrSpecId(pub u32);

/// Opt-in side table of written clause extents (spec/ast.md §27, WP-3703).
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct ClauseExtents {
    on: bool,
    mem_inits: Vec<(DeclId, MemInitListExtent)>,
    mem_init_index: FxHashMap<DeclId, u32>,
    bases: Vec<(DeclId, BaseClauseExtent)>,
    base_index: FxHashMap<DeclId, u32>,
    targs: Vec<TemplateArgListExtent>,
    targs_by_langle: FxHashMap<Loc, u32>,
    targs_by_rangle: FxHashMap<Loc, u32>,
    targs_by_name: FxHashMap<Loc, u32>,
    targs_by_decl: FxHashMap<DeclId, u32>,
    lambdas: Vec<(LambdaId, LambdaCaptureListExtent)>,
    lambda_index: FxHashMap<LambdaId, u32>,
    attrs: Vec<AttrSpecifierExtent>,
    attr_by_id: FxHashMap<AttrId, (u32, u32)>,
}

impl ClauseExtents {
    /// True when clause-extent recording is enabled.
    #[inline]
    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// Enables or disables recording (called at unit start / snapshot restore).
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    // -- Recording -------------------------------------------------------------

    /// Records the written ctor-initializer list of constructor `ctor`.
    pub fn record_mem_inits(&mut self, ctor: DeclId, colon: Loc, items: Vec<MemInitItemExtent>) {
        if !self.on {
            return;
        }
        let rec = MemInitListExtent { colon, items: items.into_boxed_slice() };
        if let Some(&idx) = self.mem_init_index.get(&ctor) {
            self.mem_inits[idx as usize].1 = rec;
            return;
        }
        let idx = u32::try_from(self.mem_inits.len()).unwrap_or(u32::MAX);
        self.mem_inits.push((ctor, rec));
        self.mem_init_index.insert(ctor, idx);
    }

    /// Records the written base-clause of class definition `class`.
    pub fn record_bases(&mut self, class: DeclId, colon: Loc, items: Vec<BaseItemExtent>) {
        if !self.on {
            return;
        }
        let rec = BaseClauseExtent { colon, items: items.into_boxed_slice() };
        if let Some(&idx) = self.base_index.get(&class) {
            self.bases[idx as usize].1 = rec;
            return;
        }
        let idx = u32::try_from(self.bases.len()).unwrap_or(u32::MAX);
        self.bases.push((class, rec));
        self.base_index.insert(class, idx);
    }

    /// Records a written `< ... >` template argument list, returning its id.
    pub fn record_template_args(
        &mut self,
        name_loc: Loc,
        langle: Loc,
        rangle: Loc,
        items: Vec<TemplateArgItemExtent>,
    ) -> Option<TemplateArgListId> {
        if !self.on {
            return None;
        }
        let idx = u32::try_from(self.targs.len()).unwrap_or(u32::MAX);
        self.targs.push(TemplateArgListExtent {
            name_loc,
            langle,
            rangle,
            items: items.into_boxed_slice(),
        });
        if langle.is_valid() {
            self.targs_by_langle.entry(langle).or_insert(idx);
        }
        if rangle.is_valid() {
            self.targs_by_rangle.entry(rangle).or_insert(idx);
        }
        if name_loc.is_valid() {
            self.targs_by_name.entry(name_loc).or_insert(idx);
        }
        Some(TemplateArgListId(idx))
    }

    /// Associates a declaration (explicit or partial specialization) with the
    /// template argument list at `langle` or `rangle`.
    pub fn bind_decl_template_args(&mut self, decl: DeclId, langle: Loc) {
        if !self.on || !langle.is_valid() {
            return;
        }
        if let Some(&idx) = self.targs_by_langle.get(&langle) {
            self.targs_by_decl.insert(decl, idx);
        }
    }

    /// Updates the template name location for the template argument list at `langle`
    /// (used when the caller knows the exact template name token before `<`).
    pub fn set_template_arg_name_loc(&mut self, langle: Loc, name_loc: Loc) {
        if !self.on || !langle.is_valid() || !name_loc.is_valid() {
            return;
        }
        if let Some(&idx) = self.targs_by_langle.get(&langle) {
            self.targs[idx as usize].name_loc = name_loc;
            self.targs_by_name.entry(name_loc).or_insert(idx);
        }
    }

    /// Records the written lambda capture list of `lambda`.
    pub fn record_lambda_captures(
        &mut self,
        lambda: LambdaId,
        lbracket: Loc,
        rbracket: Loc,
        default_loc: Loc,
        default_comma: Loc,
        items: Vec<LambdaCaptureItemExtent>,
    ) {
        if !self.on {
            return;
        }
        let rec = LambdaCaptureListExtent {
            lbracket,
            rbracket,
            default_loc,
            default_comma,
            items: items.into_boxed_slice(),
        };
        if let Some(&idx) = self.lambda_index.get(&lambda) {
            self.lambdas[idx as usize].1 = rec;
            return;
        }
        let idx = u32::try_from(self.lambdas.len()).unwrap_or(u32::MAX);
        self.lambdas.push((lambda, rec));
        self.lambda_index.insert(lambda, idx);
    }

    /// Returns the current number of recorded attribute specifiers (a mark for
    /// binding newly parsed specifiers to their target).
    #[inline]
    pub fn attr_mark(&self) -> u32 {
        u32::try_from(self.attrs.len()).unwrap_or(u32::MAX)
    }

    /// Records one written attribute-specifier (including any unknown or dropped
    /// attributes), returning its [`AttrSpecId`].
    pub fn record_attr_specifier(
        &mut self,
        syntax: AttrSpecifierSyntax,
        first: Loc,
        last: Loc,
        target: AttrTarget,
        items: Vec<AttrItemExtent>,
    ) -> Option<AttrSpecId> {
        if !self.on {
            return None;
        }
        let spec_idx = u32::try_from(self.attrs.len()).unwrap_or(u32::MAX);
        for (item_idx, item) in items.iter().enumerate() {
            if let Some(a) = item.attr {
                self.attr_by_id
                    .entry(a)
                    .or_insert((spec_idx, u32::try_from(item_idx).unwrap_or(u32::MAX)));
            }
        }
        self.attrs.push(AttrSpecifierExtent {
            syntax,
            first,
            last,
            target,
            items: items.into_boxed_slice(),
        });
        Some(AttrSpecId(spec_idx))
    }

    /// Binds every [`AttrTarget::Unknown`] specifier recorded at or after `mark`
    /// to `target`.
    pub fn bind_attrs_from(&mut self, mark: u32, target: AttrTarget) {
        if !self.on {
            return;
        }
        for spec in self.attrs.get_mut(mark as usize..).unwrap_or(&mut []) {
            if spec.target == AttrTarget::Unknown {
                spec.target = target;
            }
        }
    }

    /// Binds the `decl` field of every `AttrTarget::DeclaratorPart { decl: None, .. }`
    /// recorded in `[from, to)` to `decl`.
    pub fn bind_declarator_part_decl(&mut self, from: u32, to: u32, decl: DeclId) {
        if !self.on {
            return;
        }
        let end = (to as usize).min(self.attrs.len());
        let start = (from as usize).min(end);
        for spec in &mut self.attrs[start..end] {
            if let AttrTarget::DeclaratorPart { decl: slot @ None, .. } = &mut spec.target {
                *slot = Some(decl);
            }
        }
    }

    /// Binds a specific range `[from, to)` of [`AttrTarget::Unknown`] specifiers to `target`.
    pub fn bind_attrs_range(&mut self, from: u32, to: u32, target: AttrTarget) {
        if !self.on {
            return;
        }
        let end = (to as usize).min(self.attrs.len());
        let start = (from as usize).min(end);
        for spec in &mut self.attrs[start..end] {
            if spec.target == AttrTarget::Unknown {
                spec.target = target;
            }
        }
    }

    // -- Queries ---------------------------------------------------------------

    /// Direct mem-initializer list entry for `ctor` (without following instantiation).
    pub fn raw_mem_inits(&self, ctor: DeclId) -> Option<&MemInitListExtent> {
        let &idx = self.mem_init_index.get(&ctor)?;
        Some(&self.mem_inits[idx as usize].1)
    }

    /// The written mem-initializer list for `ctor` (following `instantiated_from`
    /// for an instantiated constructor that shares its pattern's list).
    pub fn mem_inits<'a>(&'a self, ast: &Ast, ctor: DeclId) -> Option<&'a MemInitListExtent> {
        let def = ast.definition(ctor).unwrap_or(ctor);
        if let Some(m) = self.raw_mem_inits(def).or_else(|| self.raw_mem_inits(ctor)) {
            return Some(m);
        }
        let pat = ast.instantiated_from(def).or_else(|| ast.instantiated_from(ctor))?;
        let pdef = ast.definition(pat).unwrap_or(pat);
        self.raw_mem_inits(pdef).or_else(|| self.raw_mem_inits(pat))
    }

    /// The written mem-initializer item for a [`CtorInit`] of `ctor`; `None` for
    /// an implicit initializer (`!ci.is_written()`).
    pub fn mem_init_for<'a>(
        &'a self,
        ast: &Ast,
        ctor: DeclId,
        ci: &CtorInit,
    ) -> Option<&'a MemInitItemExtent> {
        if !ci.is_written() {
            return None;
        }
        let list = self.mem_inits(ast, ctor)?;
        list.items.get(usize::from(ci.written_index))
    }

    /// Direct base-clause entry for `class` (without following instantiation).
    pub fn raw_bases(&self, class: DeclId) -> Option<&BaseClauseExtent> {
        let &idx = self.base_index.get(&class)?;
        Some(&self.bases[idx as usize].1)
    }

    /// The written base-clause for `class` (following `definition` and
    /// `instantiated_from` for class template specializations).
    pub fn bases<'a>(&'a self, ast: &Ast, class: DeclId) -> Option<&'a BaseClauseExtent> {
        let def = ast.definition(class).unwrap_or(class);
        if let Some(b) = self.raw_bases(def).or_else(|| self.raw_bases(class)) {
            return Some(b);
        }
        let pat = ast.instantiated_from(def).or_else(|| ast.instantiated_from(class))?;
        let pdef = ast.definition(pat).unwrap_or(pat);
        self.raw_bases(pdef).or_else(|| self.raw_bases(pat))
    }

    /// All recorded template argument lists in parse order.
    pub fn template_arg_lists(&self) -> &[TemplateArgListExtent] {
        &self.targs
    }

    /// Looks up a template argument list by its id.
    pub fn template_arg_list(&self, id: TemplateArgListId) -> Option<&TemplateArgListExtent> {
        self.targs.get(id.0 as usize)
    }

    /// Looks up a template argument list by its `<` location.
    pub fn template_args_at_langle(&self, langle: Loc) -> Option<TemplateArgListId> {
        self.targs_by_langle.get(&langle).copied().map(TemplateArgListId)
    }

    /// Looks up a template argument list by its `>` location.
    pub fn template_args_at_rangle(&self, rangle: Loc) -> Option<TemplateArgListId> {
        self.targs_by_rangle.get(&rangle).copied().map(TemplateArgListId)
    }

    /// Looks up a template argument list by the template name's location
    /// (matching `WrittenRef::span.lo` for a template-id name).
    pub fn template_args_at_name(&self, name_loc: Loc) -> Option<TemplateArgListId> {
        self.targs_by_name.get(&name_loc).copied().map(TemplateArgListId)
    }

    /// Reaches the written template argument list of an expression node `e`
    /// (`DeclRefExpr`, `MemberExpr`, `UnresolvedLookupExpr`,
    /// `CXXDependentScopeMemberExpr`, `DependentScopeDeclRefExpr`,
    /// `ConceptSpecializationExpr`), including rebuilt expressions in template
    /// instantiations (via their recorded closing `>` `end_loc`, WP-3704).
    pub fn template_args_of_expr(&self, ast: &Ast, e: ExprId) -> Option<TemplateArgListId> {
        match ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr
            | ExprKind::MemberExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::CXXDependentScopeMemberExpr
            | ExprKind::DependentScopeDeclRefExpr
            | ExprKind::ConceptSpecializationExpr => {
                if let Some(end) = ast.exprs.end_loc(e)
                    && let Some(id) = self.template_args_at_rangle(end)
                {
                    return Some(id);
                }
                self.template_args_at_name(ast.exprs.get(e).loc())
            }
            _ => None,
        }
    }

    /// Reaches the written template argument list of an explicit or partial
    /// specialization declaration `d` (or an instantiation of a partial
    /// specialization via `instantiated_from`).
    pub fn template_args_of_decl(&self, ast: &Ast, d: DeclId) -> Option<TemplateArgListId> {
        if let Some(&idx) = self.targs_by_decl.get(&d) {
            return Some(TemplateArgListId(idx));
        }
        let def = ast.definition(d).unwrap_or(d);
        if let Some(&idx) = self.targs_by_decl.get(&def) {
            return Some(TemplateArgListId(idx));
        }
        let first = ast.first(d);
        if let Some(&idx) = self.targs_by_decl.get(&first) {
            return Some(TemplateArgListId(idx));
        }
        if let Some(pat) = ast.instantiated_from(def).or_else(|| ast.instantiated_from(d))
            && let Some(&idx) = self.targs_by_decl.get(&pat)
        {
            return Some(TemplateArgListId(idx));
        }
        None
    }

    /// The written lambda capture list of `lambda`.
    pub fn lambda_captures(&self, lambda: LambdaId) -> Option<&LambdaCaptureListExtent> {
        let &idx = self.lambda_index.get(&lambda)?;
        Some(&self.lambdas[idx as usize].1)
    }

    /// All recorded attribute specifiers in source order (including unknown and
    /// dropped attributes).
    pub fn attr_specifiers(&self) -> &[AttrSpecifierExtent] {
        &self.attrs
    }

    /// One attribute specifier by id.
    pub fn attr_specifier(&self, id: AttrSpecId) -> Option<&AttrSpecifierExtent> {
        self.attrs.get(id.0 as usize)
    }

    /// Looks up the `(specifier, item_index)` of a kept [`AttrId`].
    pub fn attr_of_id(&self, a: AttrId) -> Option<(AttrSpecId, usize)> {
        let &(spec, item) = self.attr_by_id.get(&a)?;
        Some((AttrSpecId(spec), item as usize))
    }

    /// Iterates every `(DeclId, &MemInitListExtent)` recorded.
    pub fn mem_init_entries(&self) -> &[(DeclId, MemInitListExtent)] {
        &self.mem_inits
    }

    /// Iterates every `(DeclId, &BaseClauseExtent)` recorded.
    pub fn base_entries(&self) -> &[(DeclId, BaseClauseExtent)] {
        &self.bases
    }

    /// Iterates every `(LambdaId, &LambdaCaptureListExtent)` recorded.
    pub fn lambda_entries(&self) -> &[(LambdaId, LambdaCaptureListExtent)] {
        &self.lambdas
    }

    /// Iterates every `(DeclId, TemplateArgListId)` binding recorded.
    pub fn decl_template_arg_entries(
        &self,
    ) -> impl Iterator<Item = (DeclId, TemplateArgListId)> + '_ {
        self.targs_by_decl.iter().map(|(&d, &i)| (d, TemplateArgListId(i)))
    }

    /// Validates indices after restoring from a PCH snapshot.
    pub(crate) fn check_restored(
        &self,
        decl_len: usize,
        stmt_len: usize,
        lambda_len: usize,
        attr_len: usize,
    ) -> Result<(), &'static str> {
        for &(d, _) in &self.mem_inits {
            if d.index() as usize > decl_len {
                return Err("clause_extents mem_init decl out of range");
            }
        }
        for &(d, _) in &self.bases {
            if d.index() as usize > decl_len {
                return Err("clause_extents base decl out of range");
            }
        }
        for &(l, _) in &self.lambdas {
            if l.index() as usize > lambda_len {
                return Err("clause_extents lambda out of range");
            }
        }
        for (&d, &idx) in &self.targs_by_decl {
            if d.index() as usize > decl_len || idx as usize >= self.targs.len() {
                return Err("clause_extents decl template args out of range");
            }
        }
        for spec in &self.attrs {
            match spec.target {
                AttrTarget::Decl(d) | AttrTarget::Base(d, _) if d.index() as usize > decl_len => {
                    return Err("clause_extents attr target decl out of range");
                }
                AttrTarget::Stmt(s) if s.index() as usize > stmt_len => {
                    return Err("clause_extents attr target stmt out of range");
                }
                AttrTarget::DeclaratorPart { decl: Some(d), .. }
                    if d.index() as usize > decl_len =>
                {
                    return Err("clause_extents attr declarator target out of range");
                }
                _ => {}
            }
            for item in &spec.items {
                if let Some(a) = item.attr
                    && a.index() as usize > attr_len
                {
                    return Err("clause_extents attr id out of range");
                }
            }
        }
        Ok(())
    }

    /// Memory row (`clause_extents`), reported only when recording is on.
    pub fn mem_row(&self) -> Option<MemRow> {
        if !self.on {
            return None;
        }
        let items_bytes: usize = self
            .mem_inits
            .iter()
            .map(|(_, m)| m.items.len() * size_of::<MemInitItemExtent>())
            .sum::<usize>()
            + self
                .bases
                .iter()
                .map(|(_, b)| b.items.len() * size_of::<BaseItemExtent>())
                .sum::<usize>()
            + self
                .targs
                .iter()
                .map(|t| t.items.len() * size_of::<TemplateArgItemExtent>())
                .sum::<usize>()
            + self
                .lambdas
                .iter()
                .map(|(_, l)| l.items.len() * size_of::<LambdaCaptureItemExtent>())
                .sum::<usize>()
            + self.attrs.iter().map(|a| a.items.len() * size_of::<AttrItemExtent>()).sum::<usize>();
        let vec_live = self.mem_inits.len() * size_of::<(DeclId, MemInitListExtent)>()
            + self.bases.len() * size_of::<(DeclId, BaseClauseExtent)>()
            + self.targs.len() * size_of::<TemplateArgListExtent>()
            + self.lambdas.len() * size_of::<(LambdaId, LambdaCaptureListExtent)>()
            + self.attrs.len() * size_of::<AttrSpecifierExtent>();
        let vec_res = self.mem_inits.capacity() * size_of::<(DeclId, MemInitListExtent)>()
            + self.bases.capacity() * size_of::<(DeclId, BaseClauseExtent)>()
            + self.targs.capacity() * size_of::<TemplateArgListExtent>()
            + self.lambdas.capacity() * size_of::<(LambdaId, LambdaCaptureListExtent)>()
            + self.attrs.capacity() * size_of::<AttrSpecifierExtent>();
        let count = self.mem_inits.len()
            + self.bases.len()
            + self.targs.len()
            + self.lambdas.len()
            + self.attrs.len();
        Some(MemRow::new(
            "clause_extents",
            count as u64,
            (vec_live + items_bytes) as u64,
            (vec_res + items_bytes) as u64,
        ))
    }
}

#[cfg(test)]
mod tests {
    use crate::attr::AttrNode;
    use crate::decl::{BaseSpec, CtorInit};
    use crate::expr::ExprNode;
    use crate::stmt::StmtNode;

    #[test]
    fn core_ast_nodes_do_not_grow() {
        assert_eq!(size_of::<StmtNode>(), 16);
        assert_eq!(size_of::<AttrNode>(), 16);
        assert_eq!(size_of::<ExprNode>(), 20);
        assert_eq!(size_of::<CtorInit>(), 16);
        assert_eq!(size_of::<BaseSpec>(), 12);
    }
}
