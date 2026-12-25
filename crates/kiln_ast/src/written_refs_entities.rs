//! What a substitution key is made of (spec/ast.md §18.14.15, WP-5745): the
//! template, every declaration its arguments name, their files and the
//! namespaces argument-dependent lookup searches for them. A reader asks for
//! it for a key with skipped places, to tell whether an edit can reach them.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use kiln_source::fx::FxHashSet;
use kiln_source::{FileId, SourceManager};

use super::{SubstKeyId, SubstKind, WrittenRefs};
use crate::QualType;
use crate::assoc::associated_entities;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::DeclKind;
use crate::diag_names::DiagNames;
use crate::ids::{ArgListId, ConstValueId, DeclId, TemplateNameId, TypeId};
use crate::types::{ArgView, TemplateName, TypeNames, TypeView};

/// The declarations, files and namespaces of one key
/// ([`WrittenRefs::subst_key_entities`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEntities {
    /// The template, as written.
    pub pattern: DeclId,
    /// Every declaration in the arguments, at any depth, with the scopes
    /// around it that are not namespaces: the key's own arguments and those
    /// of every specialization the template is a member of. A template
    /// template argument stands for its template. The first declaration of
    /// each, in declaration order.
    pub arguments: Vec<DeclId>,
    /// The files with a declaration of the template or of one of
    /// `arguments`; a declaration without a position has none.
    pub files: Vec<FileId>,
    /// The namespaces associated with the arguments ([basic.lookup.argdep]),
    /// the translation unit for the global one.
    pub namespaces: Vec<DeclId>,
    /// Whether the lists are known to be whole. When not, treat the key as
    /// one any edit can reach.
    pub complete: bool,
}

#[derive(Default)]
struct Reached {
    decls: BTreeSet<DeclId>,
    namespaces: BTreeSet<DeclId>,
    types: FxHashSet<TypeId>,
    incomplete: bool,
}

impl Reached {
    fn decl(&mut self, ast: &crate::Ast, d: DeclId) {
        let mut cur = Some(d);
        while let Some(d) = cur {
            if matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
                || !self.decls.insert(ast.first(d))
            {
                return;
            }
            if let Some((_, info)) = ast.spec_info(d) {
                self.decl(ast, info.template);
                self.args(ast, info.args, false);
            }
            cur = ast.decls.get(d).ctx();
        }
    }

    /// `adl`: the arguments are the key's own, so their associated
    /// namespaces count ([`associated_entities`] walks nested arguments).
    fn args(&mut self, ast: &crate::Ast, args: ArgListId, adl: bool) {
        for &a in ast.types.args(ast.types.canonical_args(args)) {
            match a.view() {
                ArgView::Type(t) => self.ty_and_adl(ast, t, adl),
                ArgView::Value { ty, value } => {
                    self.ty_and_adl(ast, ty, adl);
                    self.value(ast, value);
                }
                ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                    self.template(ast, n, adl);
                }
                ArgView::Pack(inner) => self.args(ast, inner, adl),
                ArgView::Null | ArgView::Expr { .. } | ArgView::Profile(_) => {
                    self.incomplete = true;
                }
            }
        }
    }

    fn ty_and_adl(&mut self, ast: &crate::Ast, t: QualType, adl: bool) {
        self.ty(ast, t);
        if adl {
            let set = associated_entities(ast, t);
            self.namespaces.extend(set.namespaces.iter().copied());
            self.incomplete |= !set.incomplete_reasons().is_empty();
        }
    }

    fn template(&mut self, ast: &crate::Ast, mut n: TemplateNameId, adl: bool) {
        for _ in 0..16 {
            match ast.types.template_name_view(n) {
                TemplateName::Template(d) => {
                    self.decl(ast, d);
                    if adl {
                        self.namespaces.extend(ast.innermost_namespace(d));
                    }
                    return;
                }
                TemplateName::Qualified { underlying, .. } => n = underlying,
                _ => break,
            }
        }
        self.incomplete = true;
    }

    fn value(&mut self, ast: &crate::Ast, c: ConstValueId) {
        match ast.consts.get(c) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(d) | PtrBase::Function(d) | PtrBase::Temporary(d) => {
                    self.decl(ast, d);
                }
                PtrBase::Const(inner) => self.value(ast, inner),
                PtrBase::TypeInfo(t) => self.ty(ast, t),
                _ => {}
            },
            ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => self.decl(ast, member),
            ConstValue::Scalar(_) => {}
            ConstValue::Aggregate(img) => {
                for rel in img.relocs {
                    self.value(ast, rel.value);
                }
            }
        }
    }

    fn ty(&mut self, ast: &crate::Ast, q: QualType) {
        let mut stack = vec![q.ty()];
        while let Some(t) = stack.pop() {
            if !self.types.insert(t) {
                continue;
            }
            match ast.types.view(t) {
                TypeView::Builtin(_) | TypeView::BitInt { .. } => {}
                TypeView::Record(d) | TypeView::Enum(d) => self.decl(ast, d),
                TypeView::Pointer(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::IncompleteArray(x)
                | TypeView::Paren(x)
                | TypeView::Complex(x)
                | TypeView::Atomic(x)
                | TypeView::ExtQual { base: x, .. }
                | TypeView::Typedef { underlying: x, .. }
                | TypeView::Using { underlying: x, .. }
                | TypeView::Elaborated { named: x, .. }
                | TypeView::SubstTemplateTypeParm { replacement: x, .. }
                | TypeView::Vector { elem: x, .. }
                | TypeView::VariableArray { elem: x, .. }
                | TypeView::Decltype { underlying: x, .. }
                | TypeView::Attributed { equivalent: x, .. }
                | TypeView::Decayed { adjusted: x, .. } => stack.push(x.ty()),
                TypeView::ConstantArray(a) => stack.push(a.elem.ty()),
                TypeView::QualifiedArray { base, .. } => stack.push(base),
                TypeView::MemberPointer { pointee, class } => {
                    stack.push(pointee.ty());
                    stack.push(class);
                }
                TypeView::Function(p) => {
                    stack.push(p.ret().ty());
                    stack.extend(ast.types.params(&p).iter().map(|x| x.ty()));
                }
                TypeView::TemplateSpecialization { name, args, underlying: Some(u), .. } => {
                    self.template(ast, name, false);
                    self.args(ast, args, false);
                    stack.push(u.ty());
                }
                // A dependent type, or a form this walk does not know.
                _ => self.incomplete = true,
            }
        }
    }
}

impl WrittenRefs {
    /// The declarations the header of a key names: `decl` and every
    /// declaration in `args`, in its own arguments when it is a
    /// specialization, and in those of the specializations around it, each
    /// with the scopes around it that are not namespaces.
    pub fn header_decls(
        ast: &crate::Ast,
        decl: DeclId,
        args: Option<ArgListId>,
    ) -> FxHashSet<DeclId> {
        let mut r = Reached::default();
        if let Some(args) = args {
            r.args(ast, args, false);
        }
        r.decl(ast, decl);
        r.decls.into_iter().collect()
    }

    /// The declarations, files and namespaces of key `id`, computed for this
    /// call.
    pub fn subst_key_entities(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        id: SubstKeyId,
    ) -> KeyEntities {
        let k = self.subst_key(id);
        let pattern = Self::subst_written_decl(ast, k.template);
        let mut r = Reached::default();
        r.args(ast, k.args, true);
        let mut cur = Some(k.template);
        while let Some(d) = cur {
            if let Some((_, info)) = ast.spec_info(d) {
                r.args(ast, info.args, true);
            }
            cur = ast.decls.get(d).ctx();
        }
        let mut of = vec![k.template, pattern];
        if k.kind == SubstKind::PartialMatch
            && let Some((_, p)) = ast.partial_spec_info(k.template)
        {
            of.push(p.template);
        }
        of.extend(r.decls.iter().copied());
        let files: BTreeSet<FileId> = of
            .into_iter()
            .flat_map(|d| ast.redecls_of(d))
            .map(|d| sm.expansion_loc(ast.decls.get(d).loc()))
            .filter(|l| l.is_valid())
            .filter_map(|l| sm.file_and_offset(l).map(|(f, _)| f))
            .collect();
        KeyEntities {
            pattern,
            arguments: r.decls.into_iter().collect(),
            files: files.into_iter().collect(),
            namespaces: r.namespaces.into_iter().collect(),
            complete: !r.incomplete,
        }
    }

    /// The line of key `id` with its files and namespaces
    /// (`-fkiln-dump-key-entities`), as JSON strings in the order of their
    /// text. Nothing for a key without skipped places.
    #[expect(clippy::disallowed_methods, reason = "position: key entities dump output")]
    pub(super) fn dump_entity_line(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        names: &DiagNames<'_>,
        id: SubstKeyId,
        key: &str,
        out: &mut String,
    ) {
        if self.subst_skips(ast, id).is_none_or(|s| s.skipped == Some(0)) {
            return;
        }
        let e = self.subst_key_entities(ast, sm, id);
        let files: BTreeSet<String> = e.files.iter().map(|&f| sm.file_name(f).to_owned()).collect();
        let namespaces: BTreeSet<String> = e
            .namespaces
            .iter()
            .map(|&n| {
                if ast.decls.get(n).kind() == DeclKind::TranslationUnit {
                    return "::".to_owned();
                }
                let mut s = String::new();
                names.write_decl_name(n, true, &mut s);
                s
            })
            .collect();
        let _ = write!(out, "keys  {key} entities files=");
        write_json(files, out);
        out.push_str(" namespaces=");
        write_json(namespaces, out);
        let _ = writeln!(out, " complete={}", u8::from(e.complete));
    }
}

fn write_json(items: impl IntoIterator<Item = String>, out: &mut String) {
    out.push('[');
    for (i, s) in items.into_iter().enumerate() {
        out.push_str(if i == 0 { "\"" } else { ",\"" });
        for c in s.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out.push(']');
}
