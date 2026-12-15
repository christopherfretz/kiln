//! Names of written declarations shared by ordinary and specialization keys.

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::names::DeclNameView;
use kiln_source::FileId;

use super::{KeyCx, put_u32};

// Neither can occur as the leading DeclNameKind of an ordinary name.
const LINKAGE_TYPEDEF: u8 = 0xfe;
const POSITIONAL_NAME: u8 = 0xff;

impl<F: FnMut(FileId) -> Option<u32>> KeyCx<'_, F> {
    pub(super) fn written_name(&mut self, d: DeclId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let name = node.name();
        if let DeclNameView::DeductionGuide(template) = ast.names.view(name) {
            self.out.push(name.kind() as u8);
            return self.ent(template, depth);
        }
        if !name.is_empty() {
            return self.identity_name(name);
        }
        // [dcl.typedef]/9. Sema records the first qualifying declarator,
        // not a later alias for the same type or a pointer declarator.
        if let Some(alias) = ast.decls.typedef_for_anon(d) {
            self.out.push(LINKAGE_TYPEDEF);
            return self.identity_name(ast.decls.get(alias).name());
        }
        let kind = node.kind();
        if !matches!(kind, DeclKind::CXXRecord | DeclKind::Enum | DeclKind::Var)
            || node.has(DeclFlags::IMPLICIT)
            || !self.namespace_level(d)
        {
            return None;
        }
        let (file, _) = self.sm.offset_of(node.loc())?;
        let path = self.sm.file_name(file);
        if path.is_empty() || path.starts_with('<') {
            return None;
        }
        // Only same-kind, unnamed declarations in this physical file
        // contribute. Unrelated named declarations and location shifts
        // do not affect the ordinal. Redeclarations have one anchor.
        let ordinal = ast
            .decls
            .ids()
            .take_while(|&id| id != d)
            .filter(|&id| {
                let n = ast.decls.get(id);
                n.kind() == kind
                    && n.name().is_empty()
                    && !n.has(DeclFlags::IMPLICIT)
                    && self.sm.offset_of(n.loc()).is_some_and(|(f, _)| f == file)
                    && ast.decls.typedef_for_anon(id).is_none()
                    && self.namespace_level(id)
                    && ast.entity_key(id) == id
            })
            .count();
        self.identity.as_mut()?.positional = true;
        self.out.push(POSITIONAL_NAME);
        self.identity_symbol_text(path)?;
        put_u32(&mut self.out, u32::try_from(ordinal).ok()?);
        Some(())
    }

    fn namespace_level(&self, d: DeclId) -> bool {
        self.ast.semantic_parent(d).is_some_and(|p| {
            matches!(self.ast.decls.get(p).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
        })
    }
}
