//! Written extents of clauses for tooling clients (spec/ast.md §27, WP-3703):
//! maps the raw token locations in [`kiln_ast::clause_extents::ClauseExtents`]
//! to exact one-file byte ranges by the rule of `kiln_lex::token_range_split`
//! (spec/lex.md "Token ranges", §21.1).
//!
//! Covers all five clause kinds:
//! 1. mem-initializer lists (`:`, elements, `,`s);
//! 2. base-specifier lists (`:`, elements, `,`s);
//! 3. template argument lists (`<`, elements, `,`s, `>`, including split `>>`);
//! 4. lambda capture lists (`[`, capture-default, elements, `,`s, `]`);
//! 5. attribute specifiers (`[[...]]`, `__attribute__((...))`, `__declspec(...)`,
//!    `alignas(...)`), each attribute (including dropped/unknown ones), `,`s, and
//!    the appertaining target.
//!
//! A `catch` handler's extent is covered by [`crate::StmtExtents`] (spec/ast.md
//! §26, WP-3702).

use kiln_ast::Ast;
use kiln_ast::clause_extents::{AttrSpecId, AttrSpecifierSyntax, AttrTarget, TemplateArgListId};
use kiln_ast::decl::CtorInit;
use kiln_ast::ids::{AttrId, DeclId, ExprId, LambdaId, StmtId};
use kiln_lex::LexOptions;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

/// One-file half-open byte range: `(file, begin, end)` with `end` exclusive.
pub type ByteRange = (FileId, u32, u32);

/// The written extents of a finished unit's clauses (spec/ast.md §27).
pub struct ClauseExtents<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    interner: &'a Interner,
    opts: LexOptions,
}

impl std::fmt::Debug for ClauseExtents<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClauseExtents").finish_non_exhaustive()
    }
}

impl<'a> ClauseExtents<'a> {
    /// Creates a clause-extent view over `ast`, whose locations live in `sm`
    /// and whose identifiers `interner` holds, lexed with `opts`.
    pub fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        interner: &'a Interner,
        opts: LexOptions,
    ) -> Self {
        ClauseExtents { ast, sm, interner, opts }
    }

    /// Maps a `(first, last)` token-location pair to one file's half-open byte
    /// range, or `None` if invalid, unmappable across macro boundaries, or in
    /// scratch space (§21.1).
    fn range(&self, first: Loc, last: Loc) -> Option<ByteRange> {
        if !first.is_valid() || !last.is_valid() {
            return None;
        }
        let r = kiln_lex::token_range_split(
            self.sm,
            self.interner,
            first,
            last,
            self.opts,
            &self.ast.split_greaters,
        )?;
        (!self.sm.is_written_in_scratch_space(self.sm.loc(r.0, r.1))).then_some(r)
    }

    fn extent_pair(&self, first: Loc, last: Loc) -> Option<(Loc, Loc)> {
        self.range(first, last).map(|_| (first, last))
    }

    fn token_range(&self, tok: Loc) -> Option<ByteRange> {
        self.range(tok, tok)
    }

    fn token_extent(&self, tok: Loc) -> Option<(Loc, Loc)> {
        self.extent_pair(tok, tok)
    }

    // -- 1. Mem-initializer lists ----------------------------------------------

    /// The `:` starting constructor `ctor`'s written mem-initializer list.
    pub fn mem_init_colon_extent(&self, ctor: DeclId) -> Option<(Loc, Loc)> {
        self.token_extent(self.ast.clause_extents.mem_inits(self.ast, ctor)?.colon)
    }

    /// Byte range of the `:` starting constructor `ctor`'s mem-initializer list.
    pub fn mem_init_colon_range(&self, ctor: DeclId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.mem_inits(self.ast, ctor)?.colon)
    }

    /// Number of written mem-initializers in `ctor` (0 if none or unrecorded).
    pub fn mem_init_count(&self, ctor: DeclId) -> usize {
        self.ast.clause_extents.mem_inits(self.ast, ctor).map_or(0, |m| m.items.len())
    }

    /// Token extent of written mem-initializer `written_index` of `ctor`.
    pub fn mem_init_extent(&self, ctor: DeclId, written_index: usize) -> Option<(Loc, Loc)> {
        let item = self.ast.clause_extents.mem_inits(self.ast, ctor)?.items.get(written_index)?;
        self.extent_pair(item.first, item.last)
    }

    /// Byte range of written mem-initializer `written_index` of `ctor`.
    pub fn mem_init_range(&self, ctor: DeclId, written_index: usize) -> Option<ByteRange> {
        let item = self.ast.clause_extents.mem_inits(self.ast, ctor)?.items.get(written_index)?;
        self.range(item.first, item.last)
    }

    /// Byte range of the `,` immediately following written mem-initializer
    /// `written_index` of `ctor` (`None` for the last element).
    pub fn mem_init_comma_range(&self, ctor: DeclId, written_index: usize) -> Option<ByteRange> {
        let item = self.ast.clause_extents.mem_inits(self.ast, ctor)?.items.get(written_index)?;
        self.token_range(item.comma)
    }

    /// Token extent of the `,` immediately following written mem-initializer
    /// `written_index` of `ctor`.
    pub fn mem_init_comma_extent(&self, ctor: DeclId, written_index: usize) -> Option<(Loc, Loc)> {
        let item = self.ast.clause_extents.mem_inits(self.ast, ctor)?.items.get(written_index)?;
        self.token_extent(item.comma)
    }

    /// Byte range for a specific [`CtorInit`] of `ctor` (`None` for implicit
    /// initializers).
    pub fn mem_init_for_range(&self, ctor: DeclId, ci: &CtorInit) -> Option<ByteRange> {
        let item = self.ast.clause_extents.mem_init_for(self.ast, ctor, ci)?;
        self.range(item.first, item.last)
    }

    // -- 2. Base-specifier lists -----------------------------------------------

    /// Token extent of the `:` starting `class`'s base-clause.
    pub fn base_colon_extent(&self, class: DeclId) -> Option<(Loc, Loc)> {
        self.token_extent(self.ast.clause_extents.bases(self.ast, class)?.colon)
    }

    /// Byte range of the `:` starting `class`'s base-clause.
    pub fn base_colon_range(&self, class: DeclId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.bases(self.ast, class)?.colon)
    }

    /// Number of written base-specifiers on `class`.
    pub fn base_count(&self, class: DeclId) -> usize {
        self.ast.clause_extents.bases(self.ast, class).map_or(0, |b| b.items.len())
    }

    /// Token extent of base-specifier `index` on `class`.
    pub fn base_extent(&self, class: DeclId, index: usize) -> Option<(Loc, Loc)> {
        let item = self.ast.clause_extents.bases(self.ast, class)?.items.get(index)?;
        self.extent_pair(item.first, item.last)
    }

    /// Byte range of base-specifier `index` on `class`.
    pub fn base_range(&self, class: DeclId, index: usize) -> Option<ByteRange> {
        let item = self.ast.clause_extents.bases(self.ast, class)?.items.get(index)?;
        self.range(item.first, item.last)
    }

    /// Byte range of the `,` immediately following base-specifier `index` of
    /// `class` (`None` for the last element).
    pub fn base_comma_range(&self, class: DeclId, index: usize) -> Option<ByteRange> {
        let item = self.ast.clause_extents.bases(self.ast, class)?.items.get(index)?;
        self.token_range(item.comma)
    }

    /// Token extent of the `,` immediately following base-specifier `index`.
    pub fn base_comma_extent(&self, class: DeclId, index: usize) -> Option<(Loc, Loc)> {
        let item = self.ast.clause_extents.bases(self.ast, class)?.items.get(index)?;
        self.token_extent(item.comma)
    }

    // -- 3. Template argument lists --------------------------------------------

    /// Finds the template argument list beginning at `<` location `langle`.
    pub fn template_args_at_langle(&self, langle: Loc) -> Option<TemplateArgListId> {
        self.ast.clause_extents.template_args_at_langle(langle)
    }

    /// Finds the template argument list whose template name token is at `name_loc`
    /// (matching `WrittenRef::span.lo` for a template-id name).
    pub fn template_args_at_name(&self, name_loc: Loc) -> Option<TemplateArgListId> {
        self.ast.clause_extents.template_args_at_name(name_loc)
    }

    /// Finds the template argument list of expression `e` (including rebuilt
    /// expressions in template instantiations).
    pub fn template_args_of_expr(&self, e: ExprId) -> Option<TemplateArgListId> {
        self.ast.clause_extents.template_args_of_expr(self.ast, e)
    }

    /// Finds the template argument list of explicit or partial specialization `d`.
    pub fn template_args_of_decl(&self, d: DeclId) -> Option<TemplateArgListId> {
        self.ast.clause_extents.template_args_of_decl(self.ast, d)
    }

    /// All recorded template argument list ids in parse order.
    pub fn template_arg_list_ids(&self) -> impl Iterator<Item = TemplateArgListId> {
        (0..self.ast.clause_extents.template_arg_lists().len())
            .map(|i| TemplateArgListId(u32::try_from(i).unwrap_or(u32::MAX)))
    }

    /// Byte range of `<` for template argument list `id`.
    pub fn template_arg_langle_range(&self, id: TemplateArgListId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.template_arg_list(id)?.langle)
    }

    /// Byte range of `>` for template argument list `id` (1 byte when split from `>>`).
    pub fn template_arg_rangle_range(&self, id: TemplateArgListId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.template_arg_list(id)?.rangle)
    }

    /// Token extent of `<` for template argument list `id`.
    pub fn template_arg_langle_extent(&self, id: TemplateArgListId) -> Option<(Loc, Loc)> {
        self.token_extent(self.ast.clause_extents.template_arg_list(id)?.langle)
    }

    /// Token extent of `>` for template argument list `id`.
    pub fn template_arg_rangle_extent(&self, id: TemplateArgListId) -> Option<(Loc, Loc)> {
        self.token_extent(self.ast.clause_extents.template_arg_list(id)?.rangle)
    }

    /// Number of written template arguments in list `id` (excludes defaults).
    pub fn template_arg_count(&self, id: TemplateArgListId) -> usize {
        self.ast.clause_extents.template_arg_list(id).map_or(0, |t| t.items.len())
    }

    /// Token extent of written template argument `index` in list `id` (`None`
    /// for out-of-range / default arguments).
    pub fn template_arg_extent(&self, id: TemplateArgListId, index: usize) -> Option<(Loc, Loc)> {
        let item = self.ast.clause_extents.template_arg_list(id)?.items.get(index)?;
        self.extent_pair(item.first, item.last)
    }

    /// Byte range of written template argument `index` in list `id`.
    pub fn template_arg_range(&self, id: TemplateArgListId, index: usize) -> Option<ByteRange> {
        let item = self.ast.clause_extents.template_arg_list(id)?.items.get(index)?;
        self.range(item.first, item.last)
    }

    /// Byte range of the `,` immediately following written template argument
    /// `index` in list `id` (`None` for the last argument).
    pub fn template_arg_comma_range(
        &self,
        id: TemplateArgListId,
        index: usize,
    ) -> Option<ByteRange> {
        let item = self.ast.clause_extents.template_arg_list(id)?.items.get(index)?;
        self.token_range(item.comma)
    }

    // -- 4. Lambda capture lists -----------------------------------------------

    /// Byte range of `[` for `lambda`.
    pub fn lambda_lbracket_range(&self, lambda: LambdaId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.lambda_captures(lambda)?.lbracket)
    }

    /// Byte range of `]` for `lambda`.
    pub fn lambda_rbracket_range(&self, lambda: LambdaId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.lambda_captures(lambda)?.rbracket)
    }

    /// Byte range of the capture-default (`=` or `&`) for `lambda`, if written.
    pub fn lambda_default_range(&self, lambda: LambdaId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.lambda_captures(lambda)?.default_loc)
    }

    /// Byte range of the `,` immediately after the capture-default of `lambda`.
    pub fn lambda_default_comma_range(&self, lambda: LambdaId) -> Option<ByteRange> {
        self.token_range(self.ast.clause_extents.lambda_captures(lambda)?.default_comma)
    }

    /// Number of explicitly written captures of `lambda` (implicit captures are
    /// not counted).
    pub fn lambda_capture_count(&self, lambda: LambdaId) -> usize {
        self.ast.clause_extents.lambda_captures(lambda).map_or(0, |l| l.items.len())
    }

    /// Token extent of explicitly written capture `written_index` of `lambda`
    /// (`None` for implicit captures / out-of-range).
    pub fn lambda_capture_extent(
        &self,
        lambda: LambdaId,
        written_index: usize,
    ) -> Option<(Loc, Loc)> {
        let item = self.ast.clause_extents.lambda_captures(lambda)?.items.get(written_index)?;
        self.extent_pair(item.first, item.last)
    }

    /// Byte range of explicitly written capture `written_index` of `lambda`.
    pub fn lambda_capture_range(
        &self,
        lambda: LambdaId,
        written_index: usize,
    ) -> Option<ByteRange> {
        let item = self.ast.clause_extents.lambda_captures(lambda)?.items.get(written_index)?;
        self.range(item.first, item.last)
    }

    /// Byte range of the `,` immediately following explicitly written capture
    /// `written_index` of `lambda` (`None` for the last capture).
    pub fn lambda_capture_comma_range(
        &self,
        lambda: LambdaId,
        written_index: usize,
    ) -> Option<ByteRange> {
        let item = self.ast.clause_extents.lambda_captures(lambda)?.items.get(written_index)?;
        self.token_range(item.comma)
    }

    // -- 5. Attributes ---------------------------------------------------------

    /// Every recorded attribute-specifier id in source order (including unknown
    /// and dropped attributes).
    pub fn attr_specifier_ids(&self) -> impl Iterator<Item = AttrSpecId> {
        (0..self.ast.clause_extents.attr_specifiers().len())
            .map(|i| AttrSpecId(u32::try_from(i).unwrap_or(u32::MAX)))
    }

    /// Syntactic form of attribute-specifier `spec`.
    pub fn attr_specifier_syntax(&self, spec: AttrSpecId) -> Option<AttrSpecifierSyntax> {
        Some(self.ast.clause_extents.attr_specifier(spec)?.syntax)
    }

    /// What attribute-specifier `spec` appertains to.
    pub fn attr_specifier_target(&self, spec: AttrSpecId) -> Option<AttrTarget> {
        Some(self.ast.clause_extents.attr_specifier(spec)?.target)
    }

    /// Token extent of the whole attribute-specifier (`[[...]]`,
    /// `__attribute__((...))`, `__declspec(...)`, or `alignas(...)`).
    pub fn attr_specifier_extent(&self, spec: AttrSpecId) -> Option<(Loc, Loc)> {
        let s = self.ast.clause_extents.attr_specifier(spec)?;
        self.extent_pair(s.first, s.last)
    }

    /// Byte range of the whole attribute-specifier.
    pub fn attr_specifier_range(&self, spec: AttrSpecId) -> Option<ByteRange> {
        let s = self.ast.clause_extents.attr_specifier(spec)?;
        self.range(s.first, s.last)
    }

    /// Number of written attributes inside specifier `spec` (including unknown
    /// and dropped ones).
    pub fn attr_item_count(&self, spec: AttrSpecId) -> usize {
        self.ast.clause_extents.attr_specifier(spec).map_or(0, |s| s.items.len())
    }

    /// Token extent of attribute `item` inside specifier `spec`.
    pub fn attr_item_extent(&self, spec: AttrSpecId, item: usize) -> Option<(Loc, Loc)> {
        let it = self.ast.clause_extents.attr_specifier(spec)?.items.get(item)?;
        self.extent_pair(it.first, it.last)
    }

    /// Byte range of attribute `item` inside specifier `spec`.
    pub fn attr_item_range(&self, spec: AttrSpecId, item: usize) -> Option<ByteRange> {
        let it = self.ast.clause_extents.attr_specifier(spec)?.items.get(item)?;
        self.range(it.first, it.last)
    }

    /// Byte range of the `,` immediately after attribute `item` inside specifier
    /// `spec` (`None` for the last attribute).
    pub fn attr_item_comma_range(&self, spec: AttrSpecId, item: usize) -> Option<ByteRange> {
        let it = self.ast.clause_extents.attr_specifier(spec)?.items.get(item)?;
        self.token_range(it.comma)
    }

    /// The kept [`AttrId`] of attribute `item` inside specifier `spec`, or
    /// `None` if sema dropped it (e.g. an unknown or ignored attribute).
    pub fn attr_item_id(&self, spec: AttrSpecId, item: usize) -> Option<AttrId> {
        self.ast.clause_extents.attr_specifier(spec)?.items.get(item)?.attr
    }

    /// Looks up the `(AttrSpecId, item_index)` of a kept [`AttrId`].
    pub fn attr_of_id(&self, a: AttrId) -> Option<(AttrSpecId, usize)> {
        self.ast.clause_extents.attr_of_id(a)
    }

    /// All attribute specifiers appertaining to declaration `d` (or to a
    /// declarator part of `d`; follows `instantiated_from` for instantiations).
    pub fn attr_specifiers_of_decl(&self, d: DeclId) -> Vec<AttrSpecId> {
        let mut target = d;
        let mut out = self.collect_decl_attr_specs(target);
        if out.is_empty()
            && let Some(pat) = self.ast.instantiated_from(d)
        {
            target = pat;
            out = self.collect_decl_attr_specs(target);
        }
        out
    }

    fn collect_decl_attr_specs(&self, d: DeclId) -> Vec<AttrSpecId> {
        self.ast
            .clause_extents
            .attr_specifiers()
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s.target {
                AttrTarget::Decl(x) if x == d => {
                    Some(AttrSpecId(u32::try_from(i).unwrap_or(u32::MAX)))
                }
                AttrTarget::DeclaratorPart { decl: Some(x), .. } if x == d => {
                    Some(AttrSpecId(u32::try_from(i).unwrap_or(u32::MAX)))
                }
                _ => None,
            })
            .collect()
    }

    /// All attribute specifiers appertaining to statement `s`.
    pub fn attr_specifiers_of_stmt(&self, s: StmtId) -> Vec<AttrSpecId> {
        self.ast
            .clause_extents
            .attr_specifiers()
            .iter()
            .enumerate()
            .filter(|&(_, sp)| sp.target == AttrTarget::Stmt(s))
            .map(|(i, _)| AttrSpecId(u32::try_from(i).unwrap_or(u32::MAX)))
            .collect()
    }

    /// All attribute specifiers appertaining to base-specifier `base_index` of
    /// class `class` (follows `definition` and `instantiated_from`).
    pub fn attr_specifiers_of_base(&self, class: DeclId, base_index: u32) -> Vec<AttrSpecId> {
        let def = self.ast.definition(class).unwrap_or(class);
        let find = |c: DeclId| -> Vec<AttrSpecId> {
            self.ast
                .clause_extents
                .attr_specifiers()
                .iter()
                .enumerate()
                .filter(|&(_, sp)| sp.target == AttrTarget::Base(c, base_index))
                .map(|(i, _)| AttrSpecId(u32::try_from(i).unwrap_or(u32::MAX)))
                .collect()
        };
        let out = find(def);
        if !out.is_empty() {
            return out;
        }
        if let Some(pat) = self.ast.instantiated_from(def) {
            let pdef = self.ast.definition(pat).unwrap_or(pat);
            return find(pdef);
        }
        out
    }
}
