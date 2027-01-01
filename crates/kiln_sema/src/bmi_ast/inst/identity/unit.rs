//! Names for comparing two parses of one translation unit (§18.12.10).
//! All cross-unit entry points start with an entity tag. Reserve zero for
//! this separate domain, then distinguish declaration and type roots.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::ArgListId;
use kiln_ast::{Ast, DeclId, QualType};

use super::{IdentityCx, UnkeyableReason, Work, checked_rename};
use crate::outcome::{Ordinals, OutcomeMap as Map};

/// The first variable declared with an unnamed namespace-scope tag.
/// Follow the lexical list as in `subst_unnamed_tag_owner`. Do not search
/// later uses of the type if this declaration has no such declarator.
pub(super) fn first_variable(ast: &Ast, tag: DeclId) -> Option<DeclId> {
    let node = ast.decls.get(tag);
    if !matches!(node.kind(), DeclKind::CXXRecord | DeclKind::Enum)
        || !node.name().is_empty()
        || node.has(DeclFlags::IMPLICIT)
        || ast.decls.typedef_for_anon(tag).is_some()
        || !matches!(
            ast.decls.get(ast.semantic_parent(tag)?).kind(),
            DeclKind::TranslationUnit | DeclKind::Namespace
        )
        || ast.is_anonymous_record(tag)
        || ast.closure_lambda(tag).is_some()
        || (node.kind() == DeclKind::Enum
            && (ast.is_scoped_enum(tag)
                || ast
                    .decls
                    .members(tag)
                    .any(|d| ast.decls.get(d).kind() == DeclKind::EnumConstant)))
    {
        return None;
    }
    let variable = std::iter::successors(node.next(), |&d| ast.decls.get(d).next())
        .take(super::MAX_CLIENT_WORK_STEPS)
        .find(|&d| !ast.decls.get(d).has(DeclFlags::IMPLICIT))?;
    let v = ast.decls.get(variable);
    if v.kind() != DeclKind::Var
        || v.name().is_empty()
        || ast.semantic_parent(variable) != ast.semantic_parent(tag)
    {
        return None;
    }
    let mut ty = v.ty()?;
    for _ in 0..super::MAX_CLIENT_WORK_STEPS {
        if let Some(inner) = ast.types.pointee(ty).or_else(|| ast.types.element(ty)) {
            ty = inner;
        } else {
            let found = ast.types.as_record(ty).or_else(|| ast.types.as_enum(ty))?;
            return (ast.first(found) == tag).then_some(variable);
        }
    }
    None
}

/// Unit identity of a declaration under either kind of map.
pub(crate) fn encode_decl_mapped(
    ast: &Ast,
    d: DeclId,
    map: Map<'_>,
    ordinals: &Ordinals,
) -> Result<Box<[u8]>, UnkeyableReason> {
    key(ast, map, Subject::Decl(d), ordinals)
}

/// Unit identity of a canonical type, including any enclosing local owners.
pub(crate) fn encode_type_mapped(
    ast: &Ast,
    q: QualType,
    map: Map<'_>,
    ordinals: &Ordinals,
) -> Result<Box<[u8]>, UnkeyableReason> {
    key(ast, map, Subject::Type(q), ordinals)
}

/// Sort key for the instantiated call operators of one closure.
pub(crate) fn encode_args_mapped(
    ast: &Ast,
    args: ArgListId,
    map: Map<'_>,
    ordinals: &Ordinals,
) -> Result<Box<[u8]>, UnkeyableReason> {
    key(ast, map, Subject::Args(ast.types.canonical_args(args)), ordinals)
}

#[derive(Clone, Copy)]
enum Subject {
    Decl(DeclId),
    Type(QualType),
    Args(ArgListId),
}

fn key(
    ast: &Ast,
    map: Map<'_>,
    subject: Subject,
    ordinals: &Ordinals,
) -> Result<Box<[u8]>, UnkeyableReason> {
    let (rename, movement) = match map {
        Map::Identity => (None, None),
        Map::Namespace(r) => (checked_rename(Some(r))?, None),
        Map::Move(m) if std::ptr::eq(ast, m.ast()) => (None, Some(m)),
        Map::Move(_) => return Err(UnkeyableReason::InvalidRename),
    };
    let mut cx = IdentityCx::new(ast, rename, movement);
    cx.unit_scope = Some(ordinals);
    let (tag, root) = match subject {
        Subject::Decl(d) => {
            if d.index() as usize > ast.decls.len() {
                return Err(UnkeyableReason::Unsupported);
            }
            (b'D', Work::Ent { d, moved: None })
        }
        Subject::Type(q) => (b'T', Work::Ty(q)),
        Subject::Args(args) => (b'A', Work::Args(args)),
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
    use crate::{DeclIdentityMove, NamespaceRename};

    fn key(ast: &Ast, map: Map<'_>, subject: Subject) -> Result<Box<[u8]>, UnkeyableReason> {
        super::key(ast, map, subject, &Ordinals::default())
    }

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
    fn builtin_template_declarations_have_no_unit_key() {
        use crate::templ::builtins::{COMMON_TYPE, MAKE_INTEGER_SEQ, TYPE_PACK_ELEMENT};

        let mut ast = arena();
        let tu = ast.tu;
        for (name, kind) in [
            ("__make_integer_seq", MAKE_INTEGER_SEQ),
            ("__type_pack_element", TYPE_PACK_ELEMENT),
            ("__builtin_common_type", COMMON_TYPE),
        ] {
            let id = DeclName::ident(ast.symbols().intern(name));
            let builtin = ast.builder().builtin_template(tu, id, kind);
            assert_eq!(
                key(&ast, Map::Identity, Subject::Decl(builtin)),
                Err(UnkeyableReason::Unsupported),
                "{name}"
            );
        }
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

    #[test]
    fn unnamed_member_types_have_ordinals_only_in_unit_keys() {
        let mut ast = arena();
        let h = head(&ast, ast.tu, "A");
        let class = ast.builder().record(h, TagKind::Struct, None);
        let h = head(&ast, class, "");
        let union = ast.builder().record(h, TagKind::Union, None);
        let ty = ast.decls.get(union).ty().unwrap();
        let h = head(&ast, class, "u");
        ast.builder().field(h, ty, None, 0);
        let h = head(&ast, union, "a");
        let field = ast.builder().field(h, QualType::INT, None, 0);
        let sm = SourceManager::new();
        for d in [union, field] {
            assert_eq!(
                decl_identity_key_or_reason(&ast, &sm, d, None),
                Err(UnkeyableReason::UnnamedClass)
            );
            assert!(key(&ast, Map::Identity, Subject::Decl(d)).is_ok());
        }
        assert!(key(&ast, Map::Identity, Subject::Type(ty)).is_ok());
    }

    #[test]
    fn unnamed_members_count_per_class_in_declaration_order() {
        let mut ast = arena();
        let h = head(&ast, ast.tu, "Outer");
        let parent = ast.builder().record(h, TagKind::Struct, None);
        let h = head(&ast, parent, "");
        let first = ast.builder().record(h, TagKind::Union, None);
        let h = head(&ast, parent, "Named");
        let named = ast.builder().record(h, TagKind::Class, None);
        let h = head(&ast, named, "");
        let nested = ast.builder().record(h, TagKind::Union, None);
        let h = head(&ast, parent, "");
        let enumeration = ast.builder().enumeration(h, 0, None, None);
        let h = head(&ast, parent, "");
        let last = ast.builder().record(h, TagKind::Union, None);
        let index = Ordinals::default();
        assert_eq!(index.unnamed_member(&ast, last), Some((parent, 2)));
        assert_eq!(index.unnamed_member(&ast, first), Some((parent, 0)));
        assert_eq!(index.unnamed_member(&ast, nested), Some((named, 0)));
        assert_eq!(index.unnamed_member(&ast, enumeration), Some((parent, 1)));
        let keys: std::collections::BTreeSet<_> = [first, enumeration, last, nested]
            .map(|d| encode_decl_mapped(&ast, d, Map::Identity, &index).unwrap())
            .into_iter()
            .collect();
        assert_eq!(keys.len(), 4);
    }

    #[test]
    fn anonymous_objects_share_their_tags_position_only_in_unit_keys() {
        use kiln_ast::decl::DefinitionBits;
        let mut ast = arena();
        let h = head(&ast, ast.tu, "Box");
        let class = ast.builder().record(h, TagKind::Struct, None);
        let sm = SourceManager::new();

        let mut keys = std::collections::BTreeSet::new();
        for (position, name) in [(0, "x"), (1, "y")] {
            let h = head(&ast, class, "");
            let tag = ast.builder().record(h, TagKind::Union, None);
            ast.decls.begin_definition(tag);
            ast.decls.set_definition_bits(tag, DefinitionBits::ANONYMOUS);
            let h = head(&ast, tag, name);
            let leaf = ast.builder().field(h, QualType::INT, None, 0);
            ast.decls.complete_definition(tag);
            let ty = ast.decls.get(tag).ty().unwrap();
            let h = head(&ast, class, "");
            let object = ast.builder().field(h, ty, None, 0);
            let h = head(&ast, class, name);
            let path = ast.builder().indirect_field(h, QualType::INT, &[object, leaf]);
            for d in [tag, object] {
                assert_eq!(Ordinals::default().unnamed_member(&ast, d), Some((class, position)));
            }
            for d in [tag, object, leaf] {
                assert_eq!(
                    decl_identity_key_or_reason(&ast, &sm, d, None),
                    Err(UnkeyableReason::UnnamedClass)
                );
                assert!(keys.insert(key(&ast, Map::Identity, Subject::Decl(d)).unwrap()));
            }
            assert_eq!(
                key(&ast, Map::Identity, Subject::Decl(path)),
                Err(UnkeyableReason::Unsupported)
            );
            assert_eq!(
                decl_identity_key_or_reason(&ast, &sm, path, None),
                Err(UnkeyableReason::Unsupported)
            );
        }
    }

    // Vary one property at a time in the arena. The parser normally
    // creates the tag and object together and supplies all four.
    fn object_candidate(anonymous: bool) -> (Ast, DeclId, QualType) {
        let mut ast = arena();
        let h = head(&ast, ast.tu, "Box");
        let class = ast.builder().record(h, TagKind::Struct, None);
        let h = head(&ast, class, "");
        let tag = ast.builder().record(h, TagKind::Union, None);
        ast.decls.begin_definition(tag);
        if anonymous {
            ast.decls.set_definition_bits(tag, kiln_ast::decl::DefinitionBits::ANONYMOUS);
        }
        ast.decls.complete_definition(tag);
        let ty = ast.decls.get(tag).ty().unwrap();
        (ast, class, ty)
    }

    #[test]
    fn a_named_field_does_not_borrow_the_anonymous_tags_position() {
        let (mut ast, class, ty) = object_candidate(true);
        let h = head(&ast, class, "u");
        let named = ast.builder().field(h, ty, None, 0);
        assert_eq!(Ordinals::default().unnamed_member(&ast, named), None);
    }

    #[test]
    fn a_foreign_field_does_not_borrow_the_anonymous_tags_position() {
        let (mut ast, _, ty) = object_candidate(true);
        let h = head(&ast, ast.tu, "Other");
        let other = ast.builder().record(h, TagKind::Struct, None);
        let h = head(&ast, other, "");
        let foreign = ast.builder().field(h, ty, None, 0);
        assert_eq!(Ordinals::default().unnamed_member(&ast, foreign), None);
    }

    #[test]
    fn a_variable_does_not_borrow_the_anonymous_tags_position() {
        let (mut ast, class, ty) = object_candidate(true);
        let h = head(&ast, class, "");
        let variable = ast.builder().var(h, ty, kiln_ast::decl::VarSpec::new(), None);
        assert_eq!(Ordinals::default().unnamed_member(&ast, variable), None);
    }

    #[test]
    fn an_ordinary_unnamed_tag_does_not_lend_its_position() {
        let (mut ast, class, ty) = object_candidate(false);
        let h = head(&ast, class, "");
        let unnamed = ast.builder().field(h, ty, None, 0);
        assert_eq!(Ordinals::default().unnamed_member(&ast, unnamed), None);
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

    fn lambda(ast: &mut Ast, owner: DeclId) -> (DeclId, kiln_ast::ExprId) {
        let h = head(ast, owner, "");
        let r = ast.builder().record(h, TagKind::Class, None);
        let id = ast.exprs.lambdas.push(kiln_ast::lambda::LambdaData::new(r, Loc::INVALID));
        ast.decls.set_closure(r, id);
        ast.set_closure_owner(r, owner);
        let ty = ast.decls.get(r).ty().unwrap();
        (r, ast.builder().lambda_expr(id, ty, false, Loc::INVALID, Loc::INVALID))
    }

    #[test]
    fn initializer_owners_and_parameter_slots_distinguish_first_closures() {
        let mut ast = arena();
        let tu = ast.tu;
        let h = head(&ast, tu, "f");
        let ty = ast.types.function(
            QualType::VOID,
            &[QualType::INT; 2],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let f = ast.builder().function(h, DeclKind::Function, ty, FnSpec::new(), None);
        let params = [0, 1]
            .map(|i| ast.builder().param(f, DeclName::EMPTY, Loc::INVALID, QualType::INT, i, 0));
        ast.builder().set_params(f, &params).unwrap();
        let defaults = params.map(|p| {
            let (r, e) = lambda(&mut ast, p);
            ast.decls.set_default_arg(p, e).unwrap();
            r
        });
        let (body, e) = lambda(&mut ast, f);
        let s = ast.builder().expr_stmt(e);
        ast.builder().set_body(f, s).unwrap();
        let h = head(&ast, tu, "C");
        let class = ast.builder().record(h, TagKind::Struct, None);
        let h = head(&ast, class, "x");
        let field = ast.builder().field(h, QualType::INT, None, 0);
        let (dmi, init) = lambda(&mut ast, field);
        ast.decls.set_field_init(field, init).unwrap();
        let h = head(&ast, tu, "x");
        let var = ast.builder().var(h, QualType::INT, kiln_ast::decl::VarSpec::default(), None);
        let (global, init) = lambda(&mut ast, var);
        ast.builder().set_var_init(var, init).unwrap();
        let (unowned, _) = lambda(&mut ast, tu);
        let index = Ordinals::default();
        let mut keys = std::collections::BTreeSet::new();
        for r in [defaults[1], body, defaults[0], dmi, global] {
            assert!(keys.insert(encode_decl_mapped(&ast, r, Map::Identity, &index).unwrap()));
        }
        assert_eq!(
            encode_decl_mapped(&ast, unowned, Map::Identity, &index),
            Err(UnkeyableReason::Local)
        );
    }

    #[test]
    fn type_ordinals_ignore_other_declarations_and_the_order_of_queries() {
        let mut ast = arena();
        let tu = ast.tu;
        let f = function(&mut ast, tu, QualType::INT, FnSpec::new());
        let (second, e) = lambda(&mut ast, f);
        let h = head(&ast, f, "x");
        let v = ast.builder().var(h, QualType::INT, kiln_ast::decl::VarSpec::default(), None);
        let h = head(&ast, f, "Local");
        let first = ast.builder().record(h, TagKind::Struct, None);
        let (third, other) = lambda(&mut ast, f);
        let decls = ast.builder().decl_stmt(&[v, first], Loc::INVALID);
        let a = ast.builder().expr_stmt(e);
        let b = ast.builder().expr_stmt(other);
        let body = ast.builder().compound(&[decls, a, b], Loc::INVALID, Loc::INVALID);
        ast.builder().set_body(f, body).unwrap();
        let index = Ordinals::default();
        for (d, n) in [(third, 2), (first, 0), (second, 1)] {
            assert_eq!(index.get(&ast, d), Some(Ok((f, 0, n))));
        }
        let k = |r| encode_decl_mapped(&ast, r, Map::Identity, &index).unwrap();
        assert_ne!(k(second), k(third));
    }
}
