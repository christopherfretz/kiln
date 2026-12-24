//! What the parser asks about a recorded namespace-scope declaration when
//! the text at its position differs in another unit (spec/modules.md §6,
//! WP-5893).

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_diag::DiagId;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::{UnitKind, internal};
use crate::Sema;

/// What a recorded declaration declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    /// No entity: a `static_assert`, an empty declaration.
    Nothing,
    /// One function or function template at namespace scope; no name for an
    /// operator. `all`: its whole declaration tells it from others, not
    /// only its parameters (a template: [temp.over.link]/6).
    Function { name: Option<Symbol>, all: bool },
    /// Variables.
    Variable,
    /// A class, an enumeration, an alias, a concept or a class or alias
    /// template: later declarations are built on it.
    Type,
    /// Anything else: a member defined outside its class, a specialization,
    /// a using-directive, a linkage specification.
    Other,
}

/// See [`Sema::module_text_decl`].
#[derive(Clone, Debug)]
pub struct TextDecl {
    pub kind: TextKind,
    /// The declarations of two units declare two entities: internal linkage
    /// ([basic.link]/3), or attached to a named module ([module.unit]/7).
    pub own: bool,
    /// The names a user can name it by; `None`: not certain.
    pub names: Option<Vec<Symbol>>,
}

impl Sema<'_, '_> {
    /// What the recorded declarations `lo..hi` are, seen from the current
    /// unit.
    pub fn module_text_decl(&self, lo: u32, hi: u32) -> TextDecl {
        let tops = self.text_tops(lo, hi);
        let mut kind = TextKind::Nothing;
        let mut own = true;
        for &d in &tops {
            let k = self.text_kind(d);
            if k == TextKind::Nothing {
                continue;
            }
            own &= self.text_own(d);
            kind = match kind {
                TextKind::Nothing => k,
                x if x == k && !matches!(k, TextKind::Function { .. }) => k,
                // `struct S { } s;`: the variable is of the type.
                TextKind::Type | TextKind::Variable
                    if matches!(k, TextKind::Type | TextKind::Variable) =>
                {
                    TextKind::Type
                }
                _ => TextKind::Other,
            };
        }
        let own = own && kind != TextKind::Nothing;
        TextDecl { kind, own, names: self.text_names(&tops, lo, hi) }
    }

    /// Whether what `lo..hi` declares was already passed over in the
    /// current unit, here or in an earlier declaration of the same entity.
    pub fn module_text_passed(&self, lo: u32, hi: u32) -> bool {
        let cur = usize::from(self.module_current_unit());
        let Some(u) = self.ast.modules.units.get(cur) else { return false };
        let passed = |d: DeclId| {
            let k = u.merged.partition_point(|&(a, _)| a <= d.index());
            k > 0 && u.merged[k - 1].1 > d.index()
        };
        self.text_tops(lo, hi).into_iter().any(|d| self.ast.redecls_of(d).any(passed))
    }

    /// The declarations of `lo..hi` that are not a part of another one.
    fn text_tops(&self, lo: u32, hi: u32) -> Vec<DeclId> {
        let ast = &self.ast;
        let within = |d: DeclId| d.index() >= lo && d.index() < hi;
        (lo..hi)
            .map(DeclId::new)
            .filter(|&d| {
                let n = ast.decls.get(d);
                if n.has(DeclFlags::IMPLICIT)
                    || matches!(
                        n.kind(),
                        DeclKind::ImplicitParam
                            | DeclKind::ParmVar
                            | DeclKind::Empty
                            | DeclKind::EnumConstant
                            | DeclKind::TemplateTypeParm
                            | DeclKind::NonTypeTemplateParm
                            | DeclKind::TemplateTemplateParm
                    )
                    || ast.described_template(d).is_some_and(within)
                {
                    return false;
                }
                let mut c = n.ctx();
                while let Some(x) = c {
                    if within(x) && !is_block(self.kind_of(x)) {
                        return false;
                    }
                    c = ast.decls.get(x).ctx();
                }
                true
            })
            .collect()
    }

    fn text_kind(&self, d: DeclId) -> TextKind {
        let n = self.ast.decls.get(d);
        if n.ctx().is_some_and(|c| !is_scope(self.kind_of(c)))
            || self.ast.spec_info(d).is_some()
            || self.ast.member_spec_info(d).is_some()
        {
            return TextKind::Other;
        }
        match n.kind() {
            DeclKind::StaticAssert => TextKind::Nothing,
            k @ (DeclKind::Function | DeclKind::FunctionTemplate) => TextKind::Function {
                name: n.name().as_ident(),
                all: k == DeclKind::FunctionTemplate,
            },
            DeclKind::Var | DeclKind::VarTemplate => TextKind::Variable,
            DeclKind::CXXRecord
            | DeclKind::Enum
            | DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept => TextKind::Type,
            _ => TextKind::Other,
        }
    }

    /// Whether another unit's declaration at `d`'s place declares another
    /// entity than `d` does.
    fn text_own(&self, d: DeclId) -> bool {
        let ast = &self.ast;
        // The entity a member or a specialization belongs to.
        let mut e = d;
        while let Some(c) = ast.decls.get(e).ctx() {
            if is_scope(self.kind_of(c)) {
                break;
            }
            e = c;
        }
        if internal(self, e) {
            return !ast.extern_c_escapes_unnamed_namespace(ast.first(e));
        }
        // Attached to the recorded unit's named module. (What the current
        // unit attaches to its module is taken for a recorded declaration
        // of the global module: a declaration before `import M;` would be a
        // conflict with one in M's purview.)
        let mut c = ast.decls.get(d).ctx();
        while let Some(x) = c {
            if self.kind_of(x) == DeclKind::LinkageSpec {
                return false;
            }
            c = ast.decls.get(x).ctx();
        }
        let o = ast.modules.owner(ast.described_template(e).unwrap_or(e));
        o.purview && ast.modules.units.get(usize::from(o.unit)).is_some_and(|u| u.kind.is_named())
    }

    fn text_names(&self, tops: &[DeclId], lo: u32, hi: u32) -> Option<Vec<Symbol>> {
        let mut v = Vec::new();
        for &d in tops {
            if self.kind_of(d) == DeclKind::StaticAssert {
                continue;
            }
            // A member is named through its class.
            let mut e = d;
            while let Some(c) = self.ast.decls.get(e).ctx() {
                if is_scope(self.kind_of(c)) {
                    break;
                }
                e = c;
            }
            match self.ast.decls.get(e).name().as_ident() {
                Some(s) => v.push(s),
                None if self.kind_of(e) == DeclKind::Enum => {}
                None => return None,
            }
        }
        for d in (lo..hi).map(DeclId::new) {
            let n = self.ast.decls.get(d);
            if n.kind() == DeclKind::EnumConstant
                && let Some(s) = n.name().as_ident()
            {
                v.push(s);
            }
        }
        Some(v)
    }

    /// Whether the current unit can declare another entity of the name of
    /// what `lo..hi` declares, and find only its own: a header unit's
    /// declarations are all visible to its importer, where a use would
    /// find both.
    pub fn module_text_hidden(&self, lo: u32, hi: u32) -> bool {
        let cur = usize::from(self.module_current_unit());
        self.ast.modules.units.get(cur).is_some_and(|u| u.kind != UnitKind::Header)
            && !self.text_tops(lo, hi).into_iter().any(|d| self.module_visible(d))
    }

    /// The main file's declaration at `at`, after an import, is passed over
    /// for `lo..hi`, which has other tokens: warns that the imported one is
    /// used.
    pub fn module_warn_text_kept(&mut self, lo: u32, hi: u32, at: Loc) {
        let Some(&name) = self.module_text_decl(lo, hi).names.iter().flatten().next() else {
            return;
        };
        let u = &self.ast.modules.units[usize::from(self.ast.modules.owner(DeclId::new(lo)).unit)];
        let unit = match &u.module {
            Some(m) => format!("module {m}"),
            None => format!("header unit {}", u.key.trim_start_matches('"')),
        };
        let name = self.ast.symbols().as_str(name).to_owned();
        let msg = self.diag(DiagId::sema_module_text_differs, at).arg(name).arg(unit);
        self.emit(msg);
    }

    /// The text at `lo..hi` of `f` has other tokens in another unit: what a
    /// module file says about the constants in it (spec/modules.md §11.11)
    /// may be about the other ones.
    pub fn module_note_text_differs(&mut self, f: FileId, lo: u32, hi: u32) {
        let end = self.bmi.differs.entry((f, lo)).or_default();
        *end = hi.max(*end);
    }
}

fn is_block(k: DeclKind) -> bool {
    matches!(k, DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export)
}

fn is_scope(k: DeclKind) -> bool {
    is_block(k) || k == DeclKind::TranslationUnit
}
