//! Names for comparing two parses of one translation unit (§18.12.10).
//! All cross-unit entry points start with an entity tag. Reserve zero for
//! this separate domain, then distinguish declaration and type roots.

use kiln_ast::{Ast, DeclId, QualType};

use super::{DeclIdentityMove, IdentityCx, NamespaceRename, UnkeyableReason, Work, valid_rename};

#[derive(Clone, Copy)]
pub(crate) enum Map<'a> {
    Identity,
    Namespace(NamespaceRename<'a>),
    Move(&'a DeclIdentityMove<'a>),
}

#[derive(Clone, Copy)]
pub(crate) enum Subject {
    Decl(DeclId),
    Type(QualType),
}

pub(crate) fn key(ast: &Ast, map: Map<'_>, subject: Subject) -> Result<Box<[u8]>, UnkeyableReason> {
    let (rename, movement) = match map {
        Map::Identity => (None, None),
        Map::Namespace(r) if r.from == r.to => (None, None),
        Map::Namespace(r) if valid_rename(r) => (Some(r), None),
        Map::Namespace(_) => return Err(UnkeyableReason::InvalidRename),
        Map::Move(m) if std::ptr::eq(ast, m.ast) => (None, Some(m)),
        Map::Move(_) => return Err(UnkeyableReason::InvalidRename),
    };
    let mut cx = IdentityCx::new(ast, rename, movement);
    cx.unit_scope = true;
    let (tag, root) = match subject {
        Subject::Decl(d) => {
            if d.index() as usize > ast.decls.len() {
                return Err(UnkeyableReason::Unsupported);
            }
            (b'D', Work::Ent { d, moved: None })
        }
        Subject::Type(q) => (b'T', Work::Ty(q)),
    };
    cx.out.extend_from_slice(&[0, tag]);
    cx.work.push(root);
    cx.run().ok_or_else(|| cx.why.unwrap_or(UnkeyableReason::Unsupported))?;
    Ok(cx.out.into_boxed_slice())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::DeclHead;
    use kiln_ast::decl::{DeclKind, FnSpec, FnStorage, TagKind};
    use kiln_ast::names::DeclName;
    use kiln_ast::types::{ExcSpec, FuncInfo, TypeContext};
    use kiln_source::symbol::Interner;
    use kiln_source::{Loc, SourceManager};

    use super::super::decl_identity_key_or_reason;
    use super::*;

    fn arena() -> Ast {
        Ast::new(Arc::new(Interner::new()), TypeContext::default())
    }

    fn head(ast: &Ast, owner: DeclId, name: &str) -> DeclHead {
        let id = if name.is_empty() {
            DeclName::EMPTY
        } else {
            DeclName::ident(ast.symbols().intern(name))
        };
        DeclHead::new(owner, id, Loc::INVALID)
    }

    fn namespace(ast: &mut Ast, owner: DeclId, name: &str) -> DeclId {
        let h = head(ast, owner, name);
        ast.builder().namespace(h, false, None)
    }

    fn function(ast: &mut Ast, owner: DeclId, param: QualType, spec: FnSpec) -> DeclId {
        let h = head(ast, owner, "f");
        let ty = ast.types.function(QualType::VOID, &[param], FuncInfo::default(), ExcSpec::None);
        ast.builder().function(h, DeclKind::Function, ty, spec, None)
    }

    #[test]
    fn internal_overloads_keep_the_signature_and_linkage() {
        let mut ast = arena();
        let tu = ast.tu;
        let internal = FnSpec::new().with_storage(FnStorage::Static);
        let overloads = [QualType::INT, QualType::BOOL, ast.types.pointer_to(QualType::INT)]
            .map(|ty| function(&mut ast, tu, ty, internal));
        let sm = SourceManager::new();
        let keys = overloads.map(|d| {
            assert_eq!(
                decl_identity_key_or_reason(&ast, &sm, d, None),
                Err(UnkeyableReason::InternalLinkage)
            );
            key(&ast, Map::Identity, Subject::Decl(d)).unwrap()
        });
        assert_ne!(keys[0], keys[1]);
        assert_ne!(keys[1], keys[2]);
        assert_ne!(keys[0], keys[2]);

        let mut other = arena();
        let tu = other.tu;
        let external = function(&mut other, tu, QualType::INT, FnSpec::new());
        let cross = decl_identity_key_or_reason(&other, &sm, external, None).unwrap();
        let unit = key(&other, Map::Identity, Subject::Decl(external)).unwrap();
        assert_ne!(unit[0], cross[0]);
        assert_eq!(&unit[2..], &*cross);
        assert_ne!(unit, keys[0]);
    }

    #[test]
    fn unnamed_components_count_at_each_depth() {
        let mut ast = arena();
        let tu = ast.tu;
        let outer = namespace(&mut ast, tu, "");
        let inner = namespace(&mut ast, outer, "");
        let keys = [tu, outer, inner].map(|ns| {
            let d = function(&mut ast, ns, QualType::INT, FnSpec::new());
            if ns != tu {
                assert_eq!(
                    decl_identity_key_or_reason(&ast, &SourceManager::new(), d, None),
                    Err(UnkeyableReason::UnnamedNamespace)
                );
            }
            key(&ast, Map::Identity, Subject::Decl(d)).unwrap()
        });
        assert_ne!(keys[0], keys[1]);
        assert_ne!(keys[1], keys[2]);
        assert_ne!(keys[0], keys[2]);
    }

    fn sample(name: &str) -> (Ast, DeclId, QualType, DeclId) {
        let mut ast = arena();
        let tu = ast.tu;
        let outer = namespace(&mut ast, tu, name);
        let ns = namespace(&mut ast, outer, "");
        let h = head(&ast, ns, "Value");
        let record = ast.builder().record(h, TagKind::Struct, None);
        let ty = ast.types.pointer_to(ast.decls.get(record).ty().unwrap());
        let f = function(&mut ast, ns, ty, FnSpec::new());
        (ast, outer, ty, f)
    }

    #[test]
    fn mapped_types_and_signatures_follow_the_named_prefix() {
        let (before, ns, ty, f) = sample("old");
        let (after, _, new_ty, new_f) = sample("app");
        let rename = NamespaceRename { from: &["old"], to: &["app"] };
        let sm = SourceManager::new();
        let plan = DeclIdentityMove::new(&before, &sm, rename, &[ns], &[]).unwrap();
        for (a, b) in
            [(Subject::Decl(f), Subject::Decl(new_f)), (Subject::Type(ty), Subject::Type(new_ty))]
        {
            let expected = key(&after, Map::Identity, b).unwrap();
            assert_ne!(key(&before, Map::Identity, a).unwrap(), expected);
            assert_eq!(key(&before, Map::Namespace(rename), a).unwrap(), expected);
            assert_eq!(key(&before, Map::Move(&plan), a).unwrap(), expected);
            assert_eq!(
                key(&after, Map::Namespace(rename), b),
                Err(UnkeyableReason::RenameCollision)
            );
            assert_eq!(key(&after, Map::Move(&plan), b), Err(UnkeyableReason::InvalidRename));
        }
    }
}
