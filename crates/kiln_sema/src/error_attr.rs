//! GNU `error("msg")` / `warning("msg")` (spec/sema.md §4.5; clang
//! `ErrorAttr`, `handleErrorAttr`, `mergeErrorAttr`, `MergeFunctionDecl`;
//! WP-4308): a call to the function that survives to code generation is
//! an error (a warning, `-Wattribute-warning`). kiln keeps the attribute
//! on the declaration and codegen gives the function `"dontcall-error"`
//! / `"dontcall-warn"` with the message, as clang does; LLVM's back end
//! then reports each call it still sees after optimization, so a
//! declared but uncalled function, or a call in a discarded statement,
//! is no error.
//!
//! [`Sema::error_attribute`] checks the first argument is a string
//! literal (clang's parser does) and keeps it with the argument count;
//! [`Sema::check_error_attrs`] checks the rest in clang's order (the
//! subject, the count), merges the attributes of one declaration and
//! those of its previous declaration, and leaves checked nodes whose
//! `a` is the message.

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::ids::RawId;
use kiln_ast::{AttrId, DeclId, ExprId, StringLitId};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;
use crate::decl::AttrArg;

impl Sema<'_, '_> {
    /// `error` / `warning` (`n`) as written: `a` = the raw `ExprId` of
    /// the first argument (0: none), `b` = the argument count; `None`
    /// after diagnosing a first argument that is not a string literal.
    pub(crate) fn error_attribute(
        &mut self,
        n: &str,
        syntax: AttrSyntax,
        shown: &str,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let a = match args.first() {
            Some(AttrArg::Expr(e)) if self.is_err_expr(*e) => return None,
            Some(AttrArg::Expr(e)) if self.string_lit_of(*e).is_some() => e.raw(),
            None => 0,
            Some(arg) => {
                let at = match arg {
                    AttrArg::Expr(e) => self.begin_loc(*e),
                    AttrArg::Ident(_, at) | AttrArg::Availability(_, at, _) => *at,
                    AttrArg::Type(_) => loc,
                };
                let msg =
                    self.diag(DiagId::parse_attribute_requires_string, at).arg(shown.to_owned());
                self.emit(msg);
                return None;
            }
        };
        let b = u32::try_from(args.len()).unwrap_or(u32::MAX);
        let flags = if n == "warning" { AttrNode::ERROR_IS_WARNING } else { 0 };
        Some(self.ast.attrs.push(AttrNode { kind: AttrKind::ERROR, syntax, flags, loc, a, b }))
    }

    /// The name clang prints for `error` / `warning` attribute `node`.
    pub(crate) fn error_attr_shown(&self, node: &AttrNode) -> String {
        let canonical =
            if node.flags & AttrNode::ERROR_IS_WARNING != 0 { "warning" } else { "error" };
        self.attr_shown(node, canonical)
    }

    /// Checks the `error` / `warning` attributes among `attrs` of `d`:
    /// `SubjectList<[Function], ErrorDiag>`, then exactly one argument;
    /// a second one on the same declaration replaces the first
    /// (`mergeErrorAttr`: the other spelling is an error and is dropped,
    /// another message a `-Wignored-attributes` warning). A function
    /// redeclaration then follows its previous declaration
    /// (`MergeFunctionDecl`, `mergeDeclAttributes`): one added by the
    /// redeclaration is an error, and the previous one is inherited.
    pub(crate) fn check_error_attrs(&mut self, d: DeclId, attrs: &mut Vec<AttrId>) {
        let function = self.kind_of(d).is_function();
        // The index of the checked one, and whether this call checked it.
        let mut own: Option<(usize, bool)> = None;
        let mut i = 0;
        while i < attrs.len() {
            let node = *self.ast.attrs.get(attrs[i]);
            if node.kind != AttrKind::ERROR {
                i += 1;
                continue;
            }
            if node.is_checked() {
                own = Some((i, false));
                i += 1;
                continue;
            }
            let Some(msg) = self.error_attr_message(function, node) else {
                attrs.remove(i);
                continue;
            };
            let checked =
                AttrNode { flags: node.flags | AttrNode::CHECKED, a: msg.raw(), b: 0, ..node };
            if let Some((j, _)) = own {
                let old = *self.ast.attrs.get(attrs[j]);
                if !self.merge_error_attr(old, checked, old.loc, checked.loc) {
                    attrs.remove(i);
                    continue;
                }
                attrs.remove(j);
                i -= 1;
            }
            attrs[i] = self.ast.attrs.push(checked);
            own = Some((i, true));
            i += 1;
        }
        if function {
            self.inherit_error_attr(d, attrs, own);
        }
    }

    /// The message of unchecked `error` / `warning` attribute `node`, or
    /// `None` after the subject or count diagnostic.
    fn error_attr_message(&mut self, function: bool, node: AttrNode) -> Option<StringLitId> {
        let shown = self.error_attr_shown(&node);
        if !function {
            let msg = self
                .diag(DiagId::sema_attribute_wrong_decl_type_error, node.loc)
                .arg(format!("'{shown}'"))
                .arg("functions");
            self.emit(msg);
            return None;
        }
        if node.b != 1 {
            let msg =
                self.diag(DiagId::parse_attribute_wrong_arg_count, node.loc).arg(shown).arg("1");
            self.emit(msg);
            return None;
        }
        let e = ExprId::from_raw(node.a)?;
        let lit = self.string_lit_of(e)?;
        Some(self.ast.exprs.string_lit(lit))
    }

    /// clang `mergeErrorAttr` of `new` into a declaration that has `old`
    /// (`old_at` and `new_at` are where clang reports each): false when
    /// the spellings differ (an error, and `new` is not added); a
    /// different message warns, and `new` replaces `old`.
    fn merge_error_attr(&mut self, old: AttrNode, new: AttrNode, old_at: Loc, new_at: Loc) -> bool {
        let is_warning = |n: &AttrNode| n.flags & AttrNode::ERROR_IS_WARNING != 0;
        if is_warning(&old) != is_warning(&new) {
            let note = self.diag(DiagId::note_conflicting_attribute, new_at);
            let msg = self
                .diag(DiagId::sema_attributes_not_compatible, old_at)
                .arg(self.error_attr_shown(&new))
                .arg(self.error_attr_shown(&old))
                .with_note(note);
            self.emit(msg);
            return false;
        }
        let text = |s: &Self, n: &AttrNode| {
            StringLitId::from_raw(n.a).map(|l| s.ast.strings.bytes(l).to_vec())
        };
        if text(self, &old) != text(self, &new) {
            let note = self.diag(DiagId::note_previous_attribute, old_at);
            let msg = self
                .diag(DiagId::sema_duplicate_attribute, new_at)
                .arg(self.error_attr_shown(&old))
                .with_note(note);
            self.emit(msg);
        }
        true
    }

    /// Function redeclaration `d` with its checked attributes `attrs`
    /// (`own`: the index of its `error` / `warning` attribute, and
    /// whether it was checked just now, not on an earlier pass) follows
    /// its previous declaration: without one there, `d`'s is an error
    /// (`err_attribute_missing_on_first_decl`) and dropped; else `d`
    /// inherits the previous one, merged with its own as clang's
    /// `mergeDeclAttributes` does (the previous message wins, an
    /// incompatible spelling keeps `d`'s own).
    fn inherit_error_attr(
        &mut self,
        d: DeclId,
        attrs: &mut Vec<AttrId>,
        own: Option<(usize, bool)>,
    ) {
        if own.is_none() && !self.ast.attrs.has_kind(AttrKind::ERROR) {
            return;
        }
        let Some(prev) = self.attr_merge_prev(d) else { return };
        if self.ast.instantiated_from(d).is_some() {
            return;
        }
        let old = self
            .ast
            .lists
            .iter::<AttrId>(self.ast.attrs.of_decl(prev))
            .map(|a| *self.ast.attrs.get(a))
            .find(|n| n.kind == AttrKind::ERROR);
        if own.is_some_and(|(_, fresh)| !fresh) {
            return;
        }
        let Some(old) = old else {
            let Some((j, _)) = own else { return };
            let node = *self.ast.attrs.get(attrs[j]);
            let name = format!("'{}'", self.error_attr_shown(&node));
            let first =
                self.diag(DiagId::note_previous_declaration, self.ast.decls.get(prev).loc());
            let msg = self
                .diag(DiagId::sema_attribute_missing_on_first_decl, node.loc)
                .arg(name)
                .with_note(first);
            self.emit(msg);
            attrs.remove(j);
            return;
        };
        if let Some((j, _)) = own {
            let node = *self.ast.attrs.get(attrs[j]);
            // `mergeErrorAttr(New, *OldAttr)`: `New`'s own attribute is
            // the existing one, the inherited one the newcomer.
            if !self.merge_error_attr(node, old, node.loc, old.loc) {
                return;
            }
            attrs.remove(j);
        }
        let copy = AttrNode { flags: old.flags | AttrNode::INHERITED, ..old };
        let id = self.ast.attrs.push(copy);
        attrs.insert(0, id);
    }
}
