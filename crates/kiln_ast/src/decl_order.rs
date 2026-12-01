//! The declaration-order contract (spec/ast.md §4.6, WP-3900): within
//! the ordered class, `DeclId` order is the order in which the
//! declarations appear in the translation unit. [`Ast::decl_order_violations`]
//! checks it over the declaration-extent table (§19), the record of every
//! written declaration.

use crate::decl::{DeclKind, TemplLinkKind};
use crate::decl_extents::DeclEnd;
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

/// The class bodies of the written classes, outermost only, as
/// translation-unit positions `[lo, hi)`, ascending.
fn class_bodies(ast: &crate::Ast, sm: &SourceManager) -> Vec<(Vec<u32>, Vec<u32>)> {
    let mut v: Vec<(Vec<u32>, Vec<u32>)> = ast
        .decl_extents
        .iter()
        .filter(|(d, e)| {
            e.body.lo.is_valid()
                && matches!(
                    ast.decls.get(*d).kind(),
                    DeclKind::CXXRecord
                        | DeclKind::ClassTemplateSpecialization
                        | DeclKind::ClassTemplatePartialSpecialization
                )
        })
        .map(|(_, e)| (tu_position(sm, e.body.lo), tu_position(sm, e.body.hi)))
        .collect();
    v.sort();
    let mut out: Vec<(Vec<u32>, Vec<u32>)> = Vec::with_capacity(v.len());
    for b in v {
        if out.last().is_none_or(|l| b.0 >= l.1) {
            out.push(b);
        }
    }
    out
}

impl crate::Ast {
    /// The violations of the declaration-order contract (spec/ast.md
    /// §4.6): written declarations of the ordered class (outside class
    /// bodies, owned by this unit, with a `DeclId` of their own) whose
    /// `DeclId` order is not the translation-unit order of their names
    /// (of their first tokens when unnamed). A declaration nested in a
    /// later one's declarator precedes it (its locus is after its
    /// declarator). Empty when the declaration-extent table is off.
    pub fn decl_order_violations(&self, sm: &SourceManager) -> Vec<String> {
        let mut out = Vec::new();
        let lc = |l: Loc| {
            sm.line_col(sm.spelling_loc(l))
                .map_or_else(
                    || "?".to_string(),
                    |x| {
                        let n = sm.file_name(x.file);
                        let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
                        format!("{base}:{}:{}", x.line, x.col)
                    },
                )
        };
        let bodies = class_bodies(self, sm);
        let in_body = |pos: &Vec<u32>| {
            let k = bodies.partition_point(|b| b.0 <= *pos);
            k > 0 && *pos < bodies[k - 1].1
        };
        // The latest position seen so far, and its declaration.
        let mut max: Option<(DeclId, Vec<u32>, Loc)> = None;
        let mut last: Option<DeclId> = None;
        for (d, e) in self.decl_extents.iter() {
            // A later row of a declaration written again under its
            // `DeclId` (an explicit instantiation, a repeated
            // specialization declaration, §19.1 "Keys").
            if std::mem::replace(&mut last, Some(d)) == Some(d) {
                continue;
            }
            if !self.in_ordered_class(d) {
                continue;
            }
            let at = if e.name.lo.is_valid() { e.name.lo } else { e.full.lo };
            if !at.is_valid() {
                continue;
            }
            let pos = tu_position(sm, at);
            if in_body(&pos) {
                continue;
            }
            let Some((p, mpos, mat)) = &max else {
                max = Some((d, pos, at));
                continue;
            };
            if pos >= *mpos {
                max = Some((d, pos, at));
                continue;
            }
            // A for-range-declaration's variables are made after the
            // for-range-initializer (their locus, [stmt.ranged]/1,
            // [stmt.expand]), which the row does not bound: a variable
            // whose row ends at its declarator is not checked.
            if e.end == DeclEnd::Other
                && matches!(self.decls.get(d).kind(), DeclKind::Var | DeclKind::Binding)
            {
                continue;
            }
            // A declaration nested in `d`'s declaration before its body (a
            // parameter, a class an elaborated-type-specifier in a
            // parameter declares) precedes `d`, whose locus is after its
            // declarator. A `static_assert` and a consteval block are made
            // from their finished condition (a consteval block's body is
            // its lambda's), so all they contain precedes them.
            let made_at_end =
                matches!(self.decls.get(d).kind(), DeclKind::StaticAssert | DeclKind::ConstevalBlock);
            let before_body = if made_at_end && e.full.hi.is_valid() {
                e.full.hi
            } else if e.body.lo.is_valid() {
                e.body.lo
            } else {
                e.own.hi
            };
            let lo = if e.full.lo.is_valid() { e.full.lo } else { e.own.lo };
            if lo.is_valid()
                && tu_position(sm, lo) <= *mpos
                && *mpos < tu_position(sm, before_body)
            {
                continue;
            }
            out.push(format!(
                "{:?} #{} at {} comes before {:?} #{} at {}",
                self.decls.get(d).kind(),
                d.index(),
                lc(at),
                self.decls.get(*p).kind(),
                p.index(),
                lc(*mat),
            ));
        }
        out
    }

    /// Whether `d` may be in the ordered class of spec/ast.md §4.6 (the
    /// class-body rule is positional, [`Self::decl_order_violations`]).
    fn in_ordered_class(&self, d: DeclId) -> bool {
        // A declaration an imported unit owns was not written here.
        if self.modules.owner(d).unit != 0 {
            return false;
        }
        // A label first named by a `goto` is declared there, before its
        // definition's row.
        if self.decls.get(d).kind() == DeclKind::Label {
            return false;
        }
        // An explicit specialization or instantiation is keyed by the
        // specialization (or member of one), which a use may have
        // declared before it (§19.1 "Keys").
        !matches!(
            self.templ_link(d).get(),
            Some((TemplLinkKind::Specialization | TemplLinkKind::MemberOfSpecialization, _))
        )
    }
}
