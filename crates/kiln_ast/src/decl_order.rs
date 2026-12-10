//! The declaration-order contract (spec/ast.md §4.6, WP-3900, WP-4760):
//! within the ordered class, `DeclId` order is the order of the declarations'
//! loci in the translation unit. [`DeclOrder`] answers which declarations are
//! in that class ([`DeclOrder::contains`]), compares any two declarations via
//! the three-valued [`DeclOrder::locus_order`] query, and checks the contract
//! over the declaration-extent table (§19) ([`DeclOrder::violations`]).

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
    // `<built-in>` (which also carries `<command line>` `-include` and
    // replayed `-include-pch` directives) is allocated after the main file
    // buffer by `enter_main_file` but preprocessed before it.
    let root_tier = u32::from(
        !sm.offset_of(cur)
            .is_some_and(|(f, _)| kiln_source::image_locs::is_predefined(sm.file_name(f))),
    );
    chain.push(root_tier);
    chain.reverse();
    chain
}

/// Compares two locations in translation-unit order ([`tu_position`]).
pub fn tu_cmp(sm: &SourceManager, a: Loc, b: Loc) -> Ordering {
    tu_position(sm, a).cmp(&tu_position(sm, b))
}

/// Compares two locations in token expansion order: [`tu_cmp`] order,
/// then, inside one macro expansion, the order the expansion produced
/// its tokens in.
pub fn token_cmp(sm: &SourceManager, a: Loc, b: Loc) -> Ordering {
    token_position(sm, a).cmp(&token_position(sm, b))
}

/// A translation-unit position ([`tu_position`]).
type Pos = Vec<u32>;

/// A token expansion-order position: translation-unit position first, then
/// root-to-leaf macro expansion path, so tokens inside a single macro
/// expansion are ordered in expansion order while preserving [`tu_position`]
/// order across files and separate macro expansions.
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

/// Where a declaration's locus can be, as positions of type `P`: at or after
/// `lo` (none: anywhere before `hi`), at or before `hi` (none: anywhere after
/// `lo`).
struct Locus<P> {
    lo: Option<P>,
    hi: Option<P>,
}

/// The declaration order of one translation unit (spec/ast.md §4.6).
pub struct DeclOrder<'a> {
    ast: &'a crate::Ast,
    sm: &'a SourceManager,
}

impl std::fmt::Debug for DeclOrder<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclOrder").finish_non_exhaustive()
    }
}

impl crate::Ast {
    /// The declaration order of this unit (spec/ast.md §4.6).
    pub fn decl_order<'a>(&'a self, sm: &'a SourceManager) -> DeclOrder<'a> {
        DeclOrder::new(self, sm)
    }

    /// Whether `d` is in the ordered class of spec/ast.md §4.6
    /// ([`DeclOrder::contains`]).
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
        DeclOrder { ast, sm }
    }

    /// The first extent row of `d` (the writing that allocated `d`'s id).
    fn first_row(&self, d: DeclId) -> Option<&'a DeclExtent> {
        self.ast.decl_extents.rows_of(d).next()
    }

    /// Whether `d` may be in the ordered class whatever its exempt flag.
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

    /// Membership predicate shared by [`Self::contains`] and
    /// [`Self::violations`] for `d`'s first row `e`.
    fn contains_row(&self, d: DeclId, e: &DeclExtent) -> bool {
        !e.order_exempt
            && self.ordered_kind(d)
            && (e.locus.is_valid() || Self::anchor(e).is_valid())
    }

    /// Whether `d` is in the ordered class of spec/ast.md §4.6: it has a
    /// row (it was written), this unit owns it, it is not a label, an
    /// explicit specialization or instantiation (or a member of one), and
    /// its first writing was parsed outside every exempt region (class
    /// bodies including delayed complete-class contexts, trailing
    /// requires-clauses, named enumerations' enum-bases).
    pub fn contains(&self, d: DeclId) -> bool {
        self.first_row(d).is_some_and(|e| self.contains_row(d, e))
    }

    /// Certified three-valued locus order of `a` and `b` (spec/ast.md §4.6,
    /// WP-4760):
    /// - `Some(Ordering::Equal)` holds **exactly** when `a == b`.
    /// - `Some(Ordering::Less)` / `Some(Ordering::Greater)` certifies that
    ///   `a`'s locus strictly precedes / follows `b`'s.
    /// - `None` means `DeclOrder` cannot prove the order; clients must fail
    ///   closed rather than fall back to `DeclId` order or raw positions.
    ///
    /// Antisymmetric: `locus_order(a, b) == locus_order(b, a).map(Ordering::reverse)`.
    ///
    /// Certifies two tiers:
    /// 1. Both declarations in the ordered class (`contains(a) && contains(b)`):
    ///    `Some(a.cmp(&b))`.
    /// 2. Otherwise, locus bounds ([`Self::locus`]) strictly separated in
    ///    [`tu_position`]: `a.hi < b.lo` yields `Some(Ordering::Less)` and
    ///    `b.hi < a.lo` yields `Some(Ordering::Greater)`.
    pub fn locus_order(&self, a: DeclId, b: DeclId) -> Option<Ordering> {
        if a == b {
            return Some(Ordering::Equal);
        }
        if self.contains(a) && self.contains(b) {
            return Some(a.cmp(&b));
        }
        let la = self.decl_locus(a)?;
        let lb = self.decl_locus(b)?;
        if let (Some(a_hi), Some(b_lo)) = (&la.hi, &lb.lo)
            && a_hi < b_lo
        {
            return Some(Ordering::Less);
        }
        if let (Some(b_hi), Some(a_lo)) = (&lb.hi, &la.lo)
            && b_hi < a_lo
        {
            return Some(Ordering::Greater);
        }
        None
    }

    /// Validated translation-unit locus bounds for Tier (ii) of
    /// [`Self::locus_order`]. Returns `None` for declarations not owned by
    /// this unit, specializations whose `DeclId` may predate their explicit
    /// row, declarations without a valid anchor, or inverted bounds.
    fn decl_locus(&self, d: DeclId) -> Option<Locus<Pos>> {
        if self.ast.modules.owner(d).unit != 0 {
            return None;
        }
        if matches!(
            self.ast.templ_link(d).get(),
            Some((TemplLinkKind::Specialization | TemplLinkKind::MemberOfSpecialization, _))
        ) {
            return None;
        }
        let e = self.first_row(d)?;
        if !e.locus.is_valid() && !Self::anchor(e).is_valid() {
            return None;
        }
        let l = self.locus(d, e, |loc| tu_position(self.sm, loc));
        if let (Some(lo), Some(hi)) = (&l.lo, &l.hi)
            && lo > hi
        {
            return None;
        }
        Some(l)
    }

    /// Where `d`'s locus can be ([basic.scope.pdecl]), from its row `e`,
    /// projected with `pos`.
    ///
    /// When the row records an explicit [`DeclExtent::locus`] (spec/ast.md
    /// §4.6, §19.2; WP-3930), that exact token position bounds both ends
    /// (`lo == hi`), except for `DeclKind::Label` (which a prior `goto` may
    /// have declared earlier). Rows without an explicit `locus` fall back to
    /// the structural bounds from `e`.
    fn locus<P: Ord + Clone>(&self, d: DeclId, e: &DeclExtent, pos: impl Fn(Loc) -> P) -> Locus<P> {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        let exact = |p: P| Locus { lo: Some(p.clone()), hi: Some(p) };
        if kind == DeclKind::Label {
            let at = if e.locus.is_valid() { pos(e.locus) } else { pos(Self::anchor(e)) };
            return Locus { lo: None, hi: Some(at) };
        }
        if e.locus.is_valid() {
            return exact(pos(e.locus));
        }
        let at = pos(Self::anchor(e));
        let after = |l: Loc| if l.is_valid() { Some(pos(l)) } else { None };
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
                exact(pos(e.name.hi))
            }
            // An unnamed class or enumeration: its head.
            DeclKind::CXXRecord | DeclKind::Enum => {
                let end = if e.body.lo.is_valid() { e.body.lo } else { e.own.hi };
                Locus { lo: Some(at), hi: after(end) }
            }
            // At the start: a linkage specification, an export block.
            DeclKind::LinkageSpec | DeclKind::Export => exact(pos(e.full.lo)),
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
                exact(pos(end))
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
                    if b.is_valid() && pos(b) >= at && (!end.is_valid() || pos(b) < pos(end)) {
                        end = b;
                    }
                }
                Locus { lo: Some(at), hi: after(end) }
            }
            DeclKind::Var | DeclKind::VarTemplate => {
                let mut end = if e.own.hi.is_valid() { e.own.hi } else { e.full.hi };
                if let Some(init) = ast.decls.var(pattern).and_then(|v| v.init) {
                    let b = ast.begin_loc(init);
                    if b.is_valid() && pos(b) > at && (!end.is_valid() || pos(b) < pos(end)) {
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
    /// the ordered class ([`Self::contains`]) whose locus cannot be after the
    /// locus of one with a smaller `DeclId` (its latest possible position is
    /// before the other's earliest in token expansion order, so misorders both
    /// across files/expansions and inside a single collapsed macro expansion
    /// are caught).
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
        let mut max: Option<(TokenPos, DeclId, Loc)> = None;
        let mut last: Option<DeclId> = None;
        for (d, e) in self.ast.decl_extents.iter() {
            // A later row of a declaration written again under its
            // `DeclId` (an explicit instantiation, a repeated
            // specialization declaration, §19.1 "Keys").
            if last.replace(d) == Some(d) {
                continue;
            }
            if !self.contains_row(d, e) {
                continue;
            }
            let at = if Self::anchor(e).is_valid() { Self::anchor(e) } else { e.locus };
            let l = self.locus(d, e, |loc| token_position(sm, loc));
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
