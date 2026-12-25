//! What the parser asks about a namespace-scope declaration of another
//! unit whose tokens are written again at the same position
//! (spec/modules.md §6, WP-5893).

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::linkage::Linkage;
use kiln_ast::templates::SpecKind;
use kiln_diag::DiagId;
use kiln_source::{FileId, Loc};

use crate::Sema;

/// Where a declaration at namespace scope stands: the innermost namespace
/// (its first declaration), and whether it has C language linkage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TextScope {
    namespace: DeclId,
    extern_c: bool,
}

impl Sema<'_, '_> {
    /// Where a declaration made now stands.
    pub fn module_text_scope(&self) -> TextScope {
        let c = self.context();
        let own = matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit);
        let outer = if own { None } else { self.ast.innermost_namespace(c) };
        TextScope {
            namespace: self.ast.primary_context(outer.unwrap_or(c)),
            extern_c: self.ctx_is_extern_c(c),
        }
    }

    /// Whether `lo..hi`, which another unit declared with the tokens
    /// written here in the same scope, declares the same entities here:
    /// none has internal linkage, and each belongs to one module, there and
    /// here ([basic.link], [basic.def.odr]/15). What has no entity (a
    /// `static_assert`, an `asm`) has its effect in each unit.
    pub fn module_text_shared(&self, lo: u32, hi: u32) -> bool {
        let module = self.module_current_attachment();
        (lo..hi).map(DeclId::new).all(|d| self.text_decl_shared(d, module))
    }

    /// [`Self::module_text_shared`] for one declaration, of `module` if it is
    /// attached to one.
    fn text_decl_shared(&self, d: DeclId, module: Option<&str>) -> bool {
        let ast = &self.ast;
        let n = ast.decls.get(d);
        let k = n.kind();
        // A part of another declaration is judged with it; what an
        // instantiation made is not written here.
        if n.has(DeclFlags::IMPLICIT) && k != DeclKind::Var // not an anonymous union's
            || matches!(k, DeclKind::ParmVar | DeclKind::ImplicitParam | DeclKind::EnumConstant)
            || !self.at_scope(d)
            || ast.spec_info(d).is_some_and(|(_, s)| {
                matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
            })
        {
            return true;
        }
        if matches!(k, DeclKind::StaticAssert | DeclKind::FileScopeAsm) {
            return false;
        }
        if ast.module_attachment(d) != module {
            return false;
        }
        match k {
            DeclKind::Typedef | DeclKind::TypeAlias => {
                n.ty().is_none_or(|t| ast.type_linkage(t) != Linkage::Internal)
            }
            // `extern "C++" const int n = 1;` is as `extern` ([dcl.link]/8).
            DeclKind::Var if ast.decls.is_single_line_linkage(d) => {
                n.ty().is_none_or(|t| ast.type_linkage(t) != Linkage::Internal)
            }
            _ => ast.linkage(d) != Linkage::Internal,
        }
    }

    /// Notes the start of a declaration that has other tokens than another
    /// unit's at the same place; `None`: not known to have.
    pub fn module_text_differs(&mut self, at: Option<Loc>) {
        self.modules.text_differs = at;
    }

    /// Notes that the declaration parsed now writes `lo..hi` of another
    /// unit again, with the same tokens: a definition among them that it
    /// declares too is one entity's, also where it is visible.
    pub fn module_text_again(&mut self, of: Option<(u32, u32)>) {
        self.modules.text_again = of.map(|(lo, hi)| (DeclId::new(lo), DeclId::new(hi)));
    }

    /// Whether `d` is one of them, of the module that a declaration made now
    /// is of.
    pub(super) fn text_again(&self, d: DeclId) -> bool {
        self.modules.text_again.is_some_and(|(lo, hi)| lo <= d && d < hi)
            && !self.module_attached_elsewhere(d)
    }

    /// The definition made now, of the main file after an import, is merged
    /// into `def`: warns if their texts are known to differ.
    pub(super) fn module_warn_text_merged(&mut self, def: DeclId) {
        let Some(at) = self.modules.text_differs else { return };
        if self.module_current_unit() != 0 {
            return;
        }
        let u = &self.ast.modules.units[usize::from(self.ast.modules.owner(def).unit)];
        let unit = match &u.module {
            Some(m) => format!("module {m}"),
            None => format!("header unit {}", u.key.trim_start_matches('"')),
        };
        let name = self.decl_name_str(self.ast.decls.get(def).name());
        let msg = self.diag(DiagId::sema_module_text_differs, at).arg(name).arg(unit);
        self.emit(msg);
    }

    /// The text at `lo..hi` of `f` is parsed again in another unit: what a
    /// module file says about the constants in it (spec/modules.md §11.11)
    /// may be about the other ones.
    pub fn module_note_text_differs(&mut self, f: FileId, lo: u32, hi: u32) {
        let end = self.bmi.differs.entry((f, lo)).or_default();
        *end = hi.max(*end);
    }
}
