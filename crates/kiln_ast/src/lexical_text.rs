//! The lexical lists against the text (spec/ast.md §6.1 "Lexical lists",
//! `KILN_VERIFY_LEXICAL_LISTS`, WP-5596).
//!
//! [`Ast::verify_lexical_lists`] checks that the lists agree with each other.
//! That a class is in the *right* one is a question about the text: the
//! innermost braces around it, or the declaration a linkage-specification or
//! `export` without braces consists of. The parser notes where those are
//! ([`TextBody`]) at other places than it opens the container a new class
//! joins, so that a container opened late, closed late or not at all shows
//! here.

use std::collections::BTreeMap;

use kiln_source::{Loc, SourceManager};

use crate::ast::Ast;
use crate::decl::{DeclFlags, DeclKind, PayloadClass};
use crate::decl_order::tu_position;
use crate::ids::{DeclId, StmtId};
use crate::lexical_lists::{LexicalList, LexicalListFault};
use crate::stmt::StmtKind;

/// The text of the body of `decl`: a class, a namespace, a
/// linkage-specification or an `export` declaration, or a function with its
/// initializers and handlers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextBody {
    /// The declaration.
    pub decl: DeclId,
    /// Its `{`, or the first token of one without braces.
    pub lo: Loc,
    /// In its last token.
    pub hi: Loc,
}

/// Why a class or enumeration the unit writes is not compared with the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextSkip {
    /// A brace around it or next to it comes from the same macro expansion.
    SameExpansion,
    /// Declared in a precompiled header, which was checked when it was made.
    BeforeParse,
    /// Restored from a module's declaration image: not recorded.
    Restored,
    /// It has no place in a file.
    Unliftable,
    /// An explicit instantiation of a class, each one written: the class has
    /// one place, that of its first mention.
    ExplicitInstantiation,
    /// C: declared in an enumerator, whose enumeration lists it.
    CEnumerator,
    /// The unit has an error.
    UnitErrors,
}

/// The containers of the text of one parse.
#[derive(Clone, Debug)]
pub struct LexicalText {
    /// The first declaration the parse can make.
    pub since: DeclId,
    /// The bodies, in the order they end.
    pub bodies: Vec<TextBody>,
    /// The unit has an error: nothing is compared.
    pub errors: bool,
}

/// Where a token is in the translation unit; the tokens of one macro
/// expansion are all where it is.
type Pos = Vec<u32>;

/// A body or compound statement around the current position.
struct Open {
    /// The scope that lists what is declared directly in it; `None` for a
    /// function body or statement.
    scope: Option<DeclId>,
    lo: Pos,
    hi: Pos,
}

impl Ast {
    /// Compares the list of every class and enumeration this unit writes with
    /// the innermost container of `text` around it. Returns how many were
    /// compared, and how many not, by reason.
    pub fn check_lexical_text(
        &self,
        sm: &SourceManager,
        text: &LexicalText,
        faults: &mut Vec<LexicalListFault>,
    ) -> (u32, BTreeMap<TextSkip, u32>) {
        let mut skips = BTreeMap::new();
        let mut tags: Vec<(Pos, DeclId)> = Vec::new();
        for d in self.decls.ids().filter(|&d| self.is_text_tag(d)) {
            let loc = sm.expansion_loc(self.decls.get(d).loc());
            let c_enum = self.lang_c
                && self
                    .decls
                    .lexical_ctx(d)
                    .is_some_and(|o| self.decls.get(o).kind() == DeclKind::Enum);
            let why = if !self.has_lexical_lists(d) {
                TextSkip::Restored
            } else if d < text.since {
                TextSkip::BeforeParse
            } else if text.errors {
                TextSkip::UnitErrors
            } else if c_enum {
                TextSkip::CEnumerator
            } else if !loc.is_valid() {
                TextSkip::Unliftable
            } else {
                tags.push((tu_position(sm, loc), d));
                continue;
            };
            *skips.entry(why).or_insert(0) += 1;
        }
        for (d, written) in self.templates.explicit_inst_qualifiers_iter() {
            if self.decls.get(d).kind().payload() != PayloadClass::Record {
                continue;
            }
            let why = if !self.has_lexical_lists(d) {
                TextSkip::Restored
            } else if text.errors {
                TextSkip::UnitErrors
            } else {
                TextSkip::ExplicitInstantiation
            };
            *skips.entry(why).or_insert(0) += written.len() as u32;
        }
        tags.sort();
        let bodies = self.text_bodies(sm, text);
        let places = self.lexical_places();
        let mut bodies = bodies.into_iter().peekable();
        let mut open: Vec<Open> = Vec::new();
        let mut compared = 0;
        for (at, d) in tags {
            while let Some(b) = bodies.next_if(|b| b.lo <= at) {
                while open.last().is_some_and(|o| o.hi < b.lo) {
                    open.pop();
                }
                open.push(b);
            }
            while open.last().is_some_and(|o| o.hi < at) {
                open.pop();
            }
            // Two tokens are at one place only in one macro expansion.
            if open.iter().any(|o| o.lo == at || o.hi == at) {
                *skips.entry(TextSkip::SameExpansion).or_insert(0) += 1;
                continue;
            }
            compared += 1;
            let around = open.iter().rev().find(|o| o.hi > at).map_or(Some(self.tu), |o| o.scope);
            // A template is listed, not its pattern.
            let list = places.get(&self.described_template(d).unwrap_or(d)).copied();
            let ok = match around {
                Some(c) => list == Some(LexicalList::Members(c)),
                None => matches!(list, Some(LexicalList::DeclStmt(_) | LexicalList::Stmt(_))),
            };
            if !ok {
                faults.push(LexicalListFault::Text { decl: d, written_in: around });
            }
        }
        (compared, skips)
    }

    /// The bodies of `text` and every compound statement, by their start, an
    /// outer one before an inner one.
    fn text_bodies(&self, sm: &SourceManager, text: &LexicalText) -> Vec<Open> {
        let mut all = Vec::new();
        for b in &text.bodies {
            let scope = match self.decls.get(b.decl).kind().payload() {
                PayloadClass::Record | PayloadClass::Namespace | PayloadClass::Scope => {
                    Some(b.decl)
                }
                // The scope of its enumerators, not of a class in them.
                PayloadClass::Enum => continue,
                _ => None,
            };
            all.push((b.lo, b.hi, scope));
        }
        for s in (1..=self.stmts.len() as u32).map(StmtId::new) {
            if self.stmts.get(s).kind() == StmtKind::CompoundStmt {
                let (lo, hi) = (self.stmts.get(s).loc(), self.stmts.rbrace(s));
                // The body of an implicit member is no text: both its braces
                // are at the class's name.
                if lo != hi {
                    all.push((lo, hi, None));
                }
            }
        }
        let valid = |&(lo, hi, _): &(Loc, Loc, _)| lo.is_valid() && hi.is_valid();
        let mut all: Vec<Open> = all
            .into_iter()
            .filter(valid)
            .map(|(lo, hi, scope)| Open { scope, lo: tu_position(sm, lo), hi: tu_position(sm, hi) })
            .collect();
        // The namespaces of `namespace a::b { }` have one pair of braces, and
        // the inner one is declared later.
        all.sort_by(|a, b| (&a.lo, &b.hi, a.scope).cmp(&(&b.lo, &a.hi, b.scope)));
        all
    }

    /// Whether `d` is a class or enumeration the unit's text declares, a
    /// friend declaration included.
    fn is_text_tag(&self, d: DeclId) -> bool {
        let n = self.decls.get(d);
        matches!(n.kind().payload(), PayloadClass::Record | PayloadClass::Enum)
            && !n.has(DeclFlags::IMPLICIT)
            && self.closure_lambda(d).is_none()
            && !self.is_made_by_instantiation(d)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::symbol::Interner;

    use super::*;
    use crate::QualType;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::{FnSpec, TagKind};
    use crate::names::DeclName;
    use crate::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};

    /// The offsets of the names are found in `SRC`.
    const SRC: &str = "struct S { struct Q; { struct L; } }; struct U;";

    struct Unit {
        sm: SourceManager,
        ast: Ast,
        file: kiln_source::FileId,
    }

    impl Unit {
        fn new() -> Unit {
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", SRC.to_owned()).unwrap();
            let types = TypeContext::new(TargetTypes::default());
            Unit { sm, ast: Ast::new(Arc::new(Interner::new()), types), file }
        }

        /// The `n`th place of `what` in the text.
        fn at(&self, what: &str, n: usize) -> Loc {
            let (at, _) = SRC.match_indices(what).nth(n).unwrap();
            self.sm.loc(self.file, at as u32)
        }

        fn class(&mut self, ctx: DeclId, name: &str) -> DeclId {
            let loc = self.at(&format!(" {name}"), 0);
            self.class_at(ctx, name, loc)
        }

        fn class_at(&mut self, ctx: DeclId, name: &str, loc: Loc) -> DeclId {
            let name = DeclName::ident(self.ast.symbols().intern(name));
            let head = DeclHead::new(ctx, name, loc);
            AstBuilder::new(&mut self.ast).record(head, TagKind::Struct, None)
        }

        fn function(&mut self, ctx: DeclId) -> DeclId {
            let ast = &mut self.ast;
            let ty = ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
            let head = DeclHead::new(ctx, DeclName::ident(ast.symbols().intern("f")), Loc::INVALID);
            AstBuilder::new(ast).function(head, DeclKind::Function, ty, FnSpec::default(), None)
        }

        /// The braces of `s` are the outermost ones of the text.
        fn check(&self, s: DeclId) -> (Vec<LexicalListFault>, u32, BTreeMap<TextSkip, u32>) {
            let body = TextBody { decl: s, lo: self.at("{", 0), hi: self.at("}", 1) };
            let text = LexicalText { since: self.ast.tu, bodies: vec![body], errors: false };
            let mut faults = Vec::new();
            let (compared, skips) = self.ast.check_lexical_text(&self.sm, &text, &mut faults);
            (faults, compared, skips)
        }
    }

    /// `Q` directly in `S`, `L` in a statement in it and `U` after it: each in
    /// the list of its text, then each in another one.
    #[test]
    fn a_class_in_a_list_its_text_is_not_in_is_a_fault() {
        for wrong in [None, Some("Q"), Some("L"), Some("U")] {
            let mut u = Unit::new();
            let tu = u.ast.tu;
            let s = u.class(tu, "S");
            let q = u.class(if wrong == Some("Q") { tu } else { s }, "Q");
            let (open, close) = (u.at("{", 1), u.at("}", 0));
            let stmt = AstBuilder::new(&mut u.ast).compound(&[], open, close);
            let l = if wrong == Some("L") {
                u.class(s, "L")
            } else {
                // A function has no member list.
                let func = u.function(s);
                let l = u.class(func, "L");
                u.ast.place_tag_in_stmt(stmt, l);
                l
            };
            let after = u.class(if wrong == Some("U") { s } else { tu }, "U");
            let fault = |decl, written_in| vec![LexicalListFault::Text { decl, written_in }];
            let want = match wrong {
                Some("Q") => fault(q, Some(s)),
                Some("L") => fault(l, None),
                Some(_) => fault(after, Some(tu)),
                None => vec![],
            };
            assert_eq!(u.check(s), (want, 4, BTreeMap::new()), "{wrong:?}");
        }
    }

    #[test]
    fn a_class_without_a_place_is_counted() {
        let mut u = Unit::new();
        let s = u.class(u.ast.tu, "S");
        u.class_at(s, "Q", Loc::INVALID);
        assert_eq!(u.check(s), (vec![], 1, BTreeMap::from([(TextSkip::Unliftable, 1)])));
    }
}
