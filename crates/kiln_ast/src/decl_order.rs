//! The declaration-order contract (spec/ast.md §4.6, WP-3900): within
//! the ordered class, `DeclId` order is the order of the declarations'
//! loci in the translation unit. [`DeclOrder`] says which declarations
//! are in that class ([`DeclOrder::contains`]) and checks the contract
//! over the declaration-extent table (§19), the record of every written
//! declaration ([`DeclOrder::violations`]).

use crate::decl::{DeclKind, TemplLinkKind};
use crate::decl_extents::{DeclEnd, DeclExtent};
use crate::ids::DeclId;
use kiln_source::{Loc, SourceManager};
use std::cmp::Ordering;

/// The position of `loc` in the translation unit, comparable
/// lexicographically: the `#include` chain from the main file down to the
/// file location of `loc`, its expansion point for a macro location. The
/// tokens of one macro expansion compare equal: the order of their
/// locations is the order the expansion allocated them in, not the order
/// the parser reads them (a macro argument's tokens are not where its
/// parameter is).
#[expect(clippy::disallowed_methods, reason = "position: decl-order TU comparison")]
pub fn tu_position(sm: &SourceManager, loc: Loc) -> Vec<u32> {
    let file = sm.expansion_loc(loc);
    let mut chain = vec![file.to_raw()];
    let mut cur = file;
    // An inclusion chain is finite; the bound only guards a malformed one.
    for _ in 0..4096 {
        let inc = sm.include_loc(cur);
        if !inc.is_valid() || inc == cur {
            break;
        }
        chain.push(inc.to_raw());
        cur = inc;
    }
    chain.reverse();
    chain
}

/// Compares two locations in translation-unit order ([`tu_position`]).
pub fn tu_cmp(sm: &SourceManager, a: Loc, b: Loc) -> Ordering {
    tu_position(sm, a).cmp(&tu_position(sm, b))
}

/// A translation-unit position ([`tu_position`]).
type Pos = Vec<u32>;

/// A token expansion-order position: translation-unit position first, then
/// root-to-leaf macro expansion path, so tokens inside a single macro
/// expansion are strictly ordered in parser order while preserving
/// [`tu_position`] order across files and separate macro expansions.
type TokenPos = (Pos, Vec<u32>);

fn token_position(sm: &SourceManager, mut loc: Loc) -> TokenPos {
    let tu = tu_position(sm, loc);
    let mut path = vec![loc.to_raw()];
    while let Some(info) = sm.expansion_info(loc) {
        loc = info.expansion.lo;
        path.push(loc.to_raw());
    }
    path.reverse();
    (tu, path)
}

/// Where a declaration's locus can be, as translation-unit positions:
/// at or after `lo` (none: anywhere before `hi`), at or before `hi`
/// (none: anywhere after `lo`).
struct Locus {
    lo: Option<Pos>,
    hi: Option<Pos>,
}

/// The declaration order of one translation unit (spec/ast.md §4.6):
/// the exempt regions, computed once from the declaration-extent table.
pub struct DeclOrder<'a> {
    ast: &'a crate::Ast,
    sm: &'a SourceManager,
    /// The exempt regions `[lo, hi)`, disjoint, ascending in token expansion
    /// order: class bodies, trailing requires-clauses, enum-bases.
    regions: Vec<(TokenPos, TokenPos)>,
}

impl std::fmt::Debug for DeclOrder<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclOrder").field("regions", &self.regions).finish_non_exhaustive()
    }
}

impl crate::Ast {
    /// The declaration order of this unit (spec/ast.md §4.6); building it
    /// walks the declaration-extent table once.
    pub fn decl_order<'a>(&'a self, sm: &'a SourceManager) -> DeclOrder<'a> {
        DeclOrder::new(self, sm)
    }

    /// Whether `d` is in the ordered class of spec/ast.md §4.6
    /// ([`DeclOrder::contains`]). Each call walks the extent table: a
    /// client asking about many declarations builds [`Self::decl_order`]
    /// once.
    pub fn in_decl_order(&self, d: DeclId, sm: &SourceManager) -> bool {
        self.decl_order(sm).contains(d)
    }

    /// The violations of the declaration-order contract
    /// ([`DeclOrder::violations`]). Empty when the declaration-extent
    /// table is off.
    pub fn decl_order_violations(&self, sm: &SourceManager) -> Vec<String> {
        self.decl_order(sm).violations()
    }
}

/// The kinds made from a function declarator.
fn is_function_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide
    )
}

impl<'a> DeclOrder<'a> {
    fn new(ast: &'a crate::Ast, sm: &'a SourceManager) -> Self {
        let mut o = DeclOrder { ast, sm, regions: Vec::new() };
        let mut v: Vec<(TokenPos, TokenPos)> = Vec::new();
        for (d, e) in ast.decl_extents.iter() {
            if let Some((lo, hi)) = o.exempt_region(d, e) {
                let (lo, hi) = (o.token_pos(lo), o.token_pos(hi));
                if lo < hi {
                    v.push((lo, hi));
                }
            }
        }
        v.sort();
        for (lo, hi) in v {
            match o.regions.last_mut() {
                Some(l) if lo < l.1 => {
                    if hi > l.1 {
                        l.1 = hi;
                    }
                }
                _ => o.regions.push((lo, hi)),
            }
        }
        o
    }

    fn pos(&self, l: Loc) -> Pos {
        tu_position(self.sm, l)
    }

    fn token_pos(&self, l: Loc) -> TokenPos {
        token_position(self.sm, l)
    }

    /// True when `d` is lexically enclosed by a non-lambda class whose body
    /// extent contains `at_pos` in token expansion order (spec/ast.md §4.6
    /// "Class bodies", WP-4756). Stops at lambda closures (their body
    /// containment is decided by the exempt-region check, so lambdas in
    /// base-clauses or out-of-line member initializers stay ordered).
    fn in_class_body_lexically(&self, d: DeclId, at_pos: &TokenPos) -> bool {
        let ast = self.ast;
        let mut cur = ast.decls.lexical_ctx(d);
        while let Some(c) = cur {
            let kind = ast.decls.get(c).kind();
            if matches!(
                kind,
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            ) {
                if ast.decls.record(c).is_some_and(|r| r.lambda.is_some()) {
                    return false;
                }
                if let Some(ext) = ast.decl_extents.get(c)
                    && ext.body.lo.is_valid()
                    && ext.body.hi.is_valid()
                    && self.token_pos(ext.body.lo) <= *at_pos
                    && *at_pos < self.token_pos(ext.body.hi)
                {
                    return true;
                }
            }
            let next = ast.decls.lexical_ctx(c);
            if next == Some(c) {
                break;
            }
            cur = next;
        }
        false
    }

    /// The region of row `e` of `d` whose declarations are exempt, as
    /// locations `[lo, hi)`:
    /// - a class body (§4.6 "Class bodies");
    /// - a function's trailing requires-clause, through the end of its
    ///   declaration before its body: the clause is parsed before sema
    ///   makes the function (it takes part in matching redeclarations), so
    ///   the declarations in it precede the function;
    /// - an enum-base (after the enumeration's name, before its body):
    ///   parsed before sema makes the enumeration (its fixed underlying
    ///   type takes part in matching redeclarations); a named
    ///   enumeration's only.
    fn exempt_region(&self, d: DeclId, e: &DeclExtent) -> Option<(Loc, Loc)> {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        let end = if e.body.lo.is_valid() { e.body.lo } else { e.own.hi };
        match kind {
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
                if e.body.lo.is_valid() =>
            {
                Some((e.body.lo, e.body.hi))
            }
            // A named one's: an unnamed enumeration's enum-base starts
            // where the enumeration does.
            DeclKind::Enum => (e.name.hi.is_valid() && end.is_valid()).then_some((e.name.hi, end)),
            k if is_function_kind(k) => {
                let r = *ast.templates.trailing_requires.get(d)?;
                let lo = ast.begin_loc(r);
                // Only a clause written in this row (a redeclaration's
                // row has its own declaration).
                let within = lo.is_valid()
                    && e.own.lo.is_valid()
                    && end.is_valid()
                    && self.token_pos(e.own.lo) <= self.token_pos(lo)
                    && self.token_pos(lo) < self.token_pos(end);
                within.then_some((lo, end))
            }
            _ => None,
        }
    }

    /// Whether token expansion-order position `p` is in an exempt region.
    fn exempt_pos(&self, p: &TokenPos) -> bool {
        let k = self.regions.partition_point(|r| r.0 <= *p);
        k > 0 && *p < self.regions[k - 1].1
    }

    /// Whether `d` (anchored at `at`) is exempt by lexical class-body
    /// containment or by lying inside an exempt region.
    fn is_exempt(&self, d: DeclId, at: Loc) -> bool {
        let at_pos = self.token_pos(at);
        self.in_class_body_lexically(d, &at_pos) || self.exempt_pos(&at_pos)
    }

    /// Whether `d` may be in the ordered class whatever its position.
    fn ordered_kind(&self, d: DeclId) -> bool {
        let ast = self.ast;
        // A declaration an imported unit owns was not written here.
        if ast.modules.owner(d).unit != 0 {
            return false;
        }
        // A label first named by a `goto` is declared there, before its
        // definition's row.
        if ast.decls.get(d).kind() == DeclKind::Label {
            return false;
        }
        // An explicit specialization or instantiation is keyed by the
        // specialization (or member of one), which a use may have
        // declared before it (§19.1 "Keys").
        !matches!(
            ast.templ_link(d).get(),
            Some((TemplLinkKind::Specialization | TemplLinkKind::MemberOfSpecialization, _))
        )
    }

    /// The position the rules place `d` at: its name, else its first
    /// token.
    fn anchor(e: &DeclExtent) -> Loc {
        if e.name.lo.is_valid() {
            e.name.lo
        } else if e.own.lo.is_valid() {
            e.own.lo
        } else {
            e.full.lo
        }
    }

    /// Whether `d` is in the ordered class of spec/ast.md §4.6: it has a
    /// row (it was written), this unit owns it, it is not a label, an
    /// explicit specialization or instantiation (or a member of one), and
    /// it is written outside every exempt region (class bodies, trailing
    /// requires-clauses, enum-bases).
    pub fn contains(&self, d: DeclId) -> bool {
        let Some(e) = self.ast.decl_extents.get(d) else { return false };
        let at = Self::anchor(e);
        self.ordered_kind(d) && at.is_valid() && !self.is_exempt(d, at)
    }

    /// Where `d`'s locus can be ([basic.scope.pdecl]), from its row `e`.
    fn locus(&self, d: DeclId, e: &DeclExtent) -> Locus {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        let at = self.pos(Self::anchor(e));
        let exact = |p: Pos| Locus { lo: Some(p.clone()), hi: Some(p) };
        let after = |l: Loc| if l.is_valid() { Some(self.pos(l)) } else { None };
        let named = e.name.lo.is_valid();
        // The templated declaration of a template's row (they share it).
        let pattern = ast.template_info(d).and_then(|i| i.pattern).unwrap_or(d);
        match kind {
            // Immediately after the name (a class's simple-template-id
            // included, which the row's name covers): a class, an
            // enumeration, a namespace, a concept.
            DeclKind::CXXRecord
            | DeclKind::ClassTemplate
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum
            | DeclKind::Namespace
            | DeclKind::Concept
                if named =>
            {
                exact(self.pos(e.name.hi))
            }
            // An unnamed class or enumeration: its head.
            DeclKind::CXXRecord | DeclKind::Enum => {
                let end = if e.body.lo.is_valid() { e.body.lo } else { e.own.hi };
                Locus { lo: Some(at), hi: after(end) }
            }
            // At the start: a linkage specification, an export block.
            DeclKind::LinkageSpec | DeclKind::Export => exact(self.pos(e.full.lo)),
            // Immediately after the whole declaration: a template
            // parameter (its default included), an enumerator-definition,
            // an alias-declaration, a namespace alias, a using-directive,
            // a `static_assert`, a consteval block.
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::EnumConstant
            | DeclKind::TypeAlias
            | DeclKind::TypeAliasTemplate
            | DeclKind::NamespaceAlias
            | DeclKind::UsingDirective
            | DeclKind::StaticAssert
            | DeclKind::ConstevalBlock => {
                let end = if e.own.hi.is_valid() { e.own.hi } else { e.full.hi };
                exact(self.pos(end))
            }
            // A using-declarator: after it, within the declaration.
            DeclKind::Using | DeclKind::UsingEnum | DeclKind::UsingPack => {
                Locus { lo: Some(at), hi: after(e.full.hi) }
            }
            // A label first named by a `goto` is declared there: only its
            // definition bounds it.
            DeclKind::Label => Locus { lo: None, hi: Some(at) },
            // A for-range-declaration's variables (and structured
            // bindings, which may be one's) are made after the
            // for-range-initializer, which the row does not bound.
            DeclKind::Var | DeclKind::Binding if e.end == DeclEnd::Other => {
                Locus { lo: Some(at), hi: None }
            }
            DeclKind::Binding => Locus { lo: Some(at), hi: None },
            // A declarator: after the complete declarator, before its
            // initializer, trailing requires-clause or body.
            k if is_function_kind(k) || k == DeclKind::FunctionTemplate => {
                let mut end = if e.body.lo.is_valid() { e.body.lo } else { e.own.hi };
                if let Some(&r) = ast.templates.trailing_requires.get(pattern) {
                    let b = ast.begin_loc(r);
                    if b.is_valid() && self.pos(b) >= at && self.pos(b) < self.pos(end) {
                        end = b;
                    }
                }
                Locus { lo: Some(at), hi: after(end) }
            }
            DeclKind::Var | DeclKind::VarTemplate => {
                let mut end = if e.own.hi.is_valid() { e.own.hi } else { e.full.hi };
                if let Some(init) = ast.decls.var(pattern).and_then(|v| v.init) {
                    let b = ast.begin_loc(init);
                    if b.is_valid() && self.pos(b) > at && self.pos(b) < self.pos(end) {
                        end = b;
                    }
                }
                Locus { lo: Some(at), hi: after(end) }
            }
            // Any other declaration: within its row.
            _ => {
                let end = if e.own.hi.is_valid() { e.own.hi } else { e.full.hi };
                Locus { lo: Some(at), hi: after(end) }
            }
        }
    }

    /// The violations of the contract (spec/ast.md §4.6): declarations of
    /// the ordered class whose locus cannot be after the locus of one with
    /// a smaller `DeclId` (its latest possible position is before the
    /// other's earliest).
    #[expect(clippy::disallowed_methods, reason = "position: decl-order violation report")]
    pub fn violations(&self) -> Vec<String> {
        let sm = self.sm;
        let lc = |l: Loc| {
            sm.line_col(sm.spelling_loc(l)).map_or_else(
                || "?".to_string(),
                |x| {
                    let n = sm.file_name(x.file);
                    let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
                    format!("{base}:{}:{}", x.line, x.col)
                },
            )
        };
        let mut out = Vec::new();
        // The latest earliest-locus seen so far, and its declaration.
        let mut max: Option<(Pos, DeclId, Loc)> = None;
        let mut last: Option<DeclId> = None;
        for (d, e) in self.ast.decl_extents.iter() {
            // A later row of a declaration written again under its
            // `DeclId` (an explicit instantiation, a repeated
            // specialization declaration, §19.1 "Keys").
            if last.replace(d) == Some(d) {
                continue;
            }
            let at = Self::anchor(e);
            if !at.is_valid()
                || !self.ordered_kind(d) && self.ast.decls.get(d).kind() != DeclKind::Label
            {
                continue;
            }
            if self.is_exempt(d, at) {
                continue;
            }
            let l = self.locus(d, e);
            if let (Some(hi), Some((mpos, p, mat))) = (&l.hi, &max)
                && hi < mpos
            {
                out.push(format!(
                    "{:?} #{} at {} comes before {:?} #{} at {}",
                    self.ast.decls.get(d).kind(),
                    d.index(),
                    lc(at),
                    self.ast.decls.get(*p).kind(),
                    p.index(),
                    lc(*mat),
                ));
            }
            if let Some(lo) = l.lo
                && max.as_ref().is_none_or(|m| lo > m.0)
            {
                max = Some((lo, d, at));
            }
        }
        out
    }
}
