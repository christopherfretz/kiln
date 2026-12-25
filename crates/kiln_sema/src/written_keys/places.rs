//! Source places in the order of the written text, for the operands a key
//! left out (spec/ast.md §18.14.15, WP-6132).
//!
//! A location that a macro produced is not comparable with one of a file, so
//! a name that a macro writes stands where the macro is expanded.

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::written_refs::{
    SubstDelegation, TemplateDeclKind, TemplateIdRecognitionBasis, WrittenRefs,
};
use kiln_source::{Loc, Span};

use super::KeyScope;
use crate::Sema;

impl Sema<'_, '_> {
    /// Whether `a` stands at or before `b`. Two tokens of one macro expansion
    /// are each at or before the other: their order is not known. So is it
    /// for a place that cannot be located, which has to count.
    pub(super) fn written_by(&self, a: Loc, b: Loc) -> bool {
        let sm = self.diags.sm();
        let (a, b) = (sm.expansion_loc(a), sm.expansion_loc(b));
        match (sm.offset_of(a), sm.offset_of(b)) {
            (Some((x, _)), Some((y, _))) if x == y => a <= b,
            (Some(_), Some(_)) => tu_cmp(sm, a, b).is_le(),
            _ => true,
        }
    }

    /// Whether the name at `name` can stand in `range`: certain when both
    /// ends of the range are in a file, else the macro at an end can write
    /// text outside the range too.
    pub(super) fn can_be_within(&self, name: Span, range: Span) -> bool {
        // The end of a name that a macro writes can be a place of the next
        // expansion.
        let end = if name.hi.is_file() { name.hi } else { name.lo };
        self.written_by(range.lo, name.lo) && self.written_by(end, range.hi)
    }

    /// The end of the name at `range`, with the template argument list
    /// written behind it. The closing `>` the parser saw bounds what the text
    /// shows: a macro can write one.
    pub(super) fn name_end(&self, range: Span) -> Loc {
        let Some(by_text) = self.template_args_end(range.hi) else { return range.hi };
        match self.ast.written_refs.template_id_recognition_at(range.lo) {
            Some(t) if !t.rangle.is_file() => range.hi,
            Some(t) => by_text.min(t.rangle.with_offset(1)),
            None => by_text,
        }
    }

    /// The written names of the template of child key `d` in the region of
    /// `s`. `None` when the child can come from a template-id that does not
    /// name its template: the region writes one whose template is known only
    /// from the arguments of `s` (a template template parameter, a member
    /// template of a dependent class), so no written name is certain to be
    /// the use that failed.
    pub(super) fn child_sites(&self, s: &KeyScope, d: SubstDelegation) -> Option<Vec<Span>> {
        let refs = &self.ast.written_refs;
        let of = |t: DeclId| self.ast.first(WrittenRefs::subst_written_decl(&self.ast, t));
        let want = of(d.template);
        let is_function = self.ast.decls.get(want).kind() == DeclKind::FunctionTemplate;
        // Function templates stand for no other kind of template, whichever
        // of them the arguments choose (`std::declval<T>()`).
        let is_open = |basis| match basis {
            TemplateIdRecognitionBasis::AssumedTemplate { .. } => false,
            TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. }
            | TemplateIdRecognitionBasis::ClassMemberTemplate { kind, .. } => {
                is_function || kind != TemplateDeclKind::Function
            }
            _ => true,
        };
        let mut out = Vec::new();
        for (w, _, _) in self.region_names(s, |_, _| true) {
            let r = refs.get(w);
            match r.entity {
                Some(e) if self.ast.decls.get(e).kind() == DeclKind::TemplateTemplateParm => {
                    return None;
                }
                Some(e) if of(e) == want => out.push(r.range),
                Some(_) => {}
                None if refs
                    .template_id_recognition_at(r.range.lo)
                    .is_some_and(|t| is_open(t.basis)) =>
                {
                    return None;
                }
                None => {}
            }
        }
        Some(out)
    }
}
