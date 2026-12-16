//! Cycle-safety and builtin-template unit tests for the iterative declaration
//! identity encoder (WP-5387).

use std::sync::Arc;

use kiln_ast::decl::{
    DeclFlags, DeclKind, DeclMisc, DefinitionBits, Members, NamespaceData, NewDecl, Payload,
    RecordData, Redecl, TagKind, TemplLink,
};
use kiln_ast::ids::ListId;
use kiln_ast::names::DeclName;
use kiln_ast::types::TypeContext;
use kiln_ast::{Ast, DeclHead, DeclId};
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

use super::{NamespaceRename, decl_identity_key};

fn empty_ast() -> (Ast, SourceManager, Arc<Interner>) {
    let interner = Arc::new(Interner::new());
    let ast = Ast::new(Arc::clone(&interner), TypeContext::default());
    (ast, SourceManager::new(), interner)
}

#[test]
fn cyclic_namespace_parent_fails_closed() {
    let (mut ast, sm, interner) = empty_ast();
    let sym = interner.intern("loop_ns");
    let first_id = ast.decls.next_id();
    let second_id = DeclId::new(first_id.index() + 1);
    let grp_first = ast.redecls.new_group(first_id);
    let grp_second = ast.redecls.new_group(second_id);
    let ns_first = ast.decls.push(
        NewDecl {
            kind: DeclKind::Namespace,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym),
            ctx: Some(second_id),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Namespace(NamespaceData {
            redecl: Redecl { prev: None, group: grp_first },
            members: Members::default(),
            flags: 0,
        }),
    );
    let ns_second = ast.decls.push(
        NewDecl {
            kind: DeclKind::Namespace,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym),
            ctx: Some(ns_first),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Namespace(NamespaceData {
            redecl: Redecl { prev: None, group: grp_second },
            members: Members::default(),
            flags: 0,
        }),
    );
    assert_eq!(ns_first, first_id);
    assert_eq!(ns_second, second_id);
    assert!(decl_identity_key(&ast, &sm, ns_first, None).is_none());
    assert!(decl_identity_key(&ast, &sm, ns_second, None).is_none());
}

#[test]
fn cyclic_record_parent_fails_closed() {
    let (mut ast, sm, interner) = empty_ast();
    let sym_a = interner.intern("CycleA");
    let sym_b = interner.intern("CycleB");
    let first_id = ast.decls.next_id();
    let second_id = DeclId::new(first_id.index() + 1);
    let grp_first = ast.redecls.new_group(first_id);
    let grp_second = ast.redecls.new_group(second_id);
    let first = ast.decls.push(
        NewDecl {
            kind: DeclKind::CXXRecord,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym_a),
            ctx: Some(second_id),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Record(RecordData {
            redecl: Redecl { prev: None, group: grp_first },
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: DefinitionBits::empty(),
            templ: TemplLink::NONE,
            lambda: None,
            tag: TagKind::Struct,
        }),
    );
    let second = ast.decls.push(
        NewDecl {
            kind: DeclKind::CXXRecord,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym_b),
            ctx: Some(first),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Record(RecordData {
            redecl: Redecl { prev: None, group: grp_second },
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: DefinitionBits::empty(),
            templ: TemplLink::NONE,
            lambda: None,
            tag: TagKind::Struct,
        }),
    );
    assert_eq!(first, first_id);
    assert_eq!(second, second_id);
    assert!(decl_identity_key(&ast, &sm, first, None).is_none());
    assert!(decl_identity_key(&ast, &sm, second, None).is_none());
}

#[test]
fn builtin_templates_have_distinct_rename_invariant_keys() {
    let (mut ast, sm, interner) = empty_ast();
    let tu = ast.tu;
    let mk_sym = interner.intern("__make_integer_seq");
    let tp_sym = interner.intern("__type_pack_element");
    let ct_sym = interner.intern("__builtin_common_type");
    let mk = ast.builder().builtin_template(
        tu,
        DeclName::ident(mk_sym),
        crate::templ::builtins::MAKE_INTEGER_SEQ,
    );
    let tp = ast.builder().builtin_template(
        tu,
        DeclName::ident(tp_sym),
        crate::templ::builtins::TYPE_PACK_ELEMENT,
    );
    let ct = ast.builder().builtin_template(
        tu,
        DeclName::ident(ct_sym),
        crate::templ::builtins::COMMON_TYPE,
    );

    let rename = NamespaceRename { from: &["legacy"], to: &["acme"] };
    let k_mk = decl_identity_key(&ast, &sm, mk, None).expect("__make_integer_seq key");
    let k_tp = decl_identity_key(&ast, &sm, tp, None).expect("__type_pack_element key");
    let k_ct = decl_identity_key(&ast, &sm, ct, None).expect("__builtin_common_type key");

    assert_ne!(k_mk, k_tp);
    assert_ne!(k_mk, k_ct);
    assert_ne!(k_tp, k_ct);
    assert_eq!(decl_identity_key(&ast, &sm, mk, Some(rename)).as_deref(), Some(k_mk.as_ref()));
    assert_eq!(decl_identity_key(&ast, &sm, tp, Some(rename)).as_deref(), Some(k_tp.as_ref()));
    assert_eq!(decl_identity_key(&ast, &sm, ct, Some(rename)).as_deref(), Some(k_ct.as_ref()));
}

#[test]
fn non_identity_decl_kinds_remain_unkeyable() {
    let (mut ast, sm, interner) = empty_ast();
    let sym = interner.intern("x");
    let tu = ast.tu;
    let empty = ast.decls.push(
        NewDecl {
            kind: DeclKind::Empty,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::EMPTY,
            ctx: Some(tu),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::None(0),
    );
    let label = ast.decls.push(
        NewDecl {
            kind: DeclKind::Label,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym),
            ctx: Some(tu),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::None(0),
    );
    let anon_struct = ast.builder().record(
        DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
        TagKind::Struct,
        None,
    );
    let bogus = DeclId::new(99_999);
    assert!(decl_identity_key(&ast, &sm, empty, None).is_none());
    assert!(decl_identity_key(&ast, &sm, label, None).is_none());
    assert!(decl_identity_key(&ast, &sm, anon_struct, None).is_none());
    assert!(decl_identity_key(&ast, &sm, bogus, None).is_none());

    // A deep non-cyclic chain of 80 nested namespaces must succeed.
    let mut cur = tu;
    for i in 0..80 {
        let s = interner.intern(&format!("ns_{i}"));
        cur = ast.builder().namespace(
            DeclHead::new(cur, DeclName::ident(s), Loc::INVALID),
            false,
            None,
        );
    }
    let leaf = ast.builder().record(
        DeclHead::new(cur, DeclName::ident(sym), Loc::INVALID),
        TagKind::Struct,
        None,
    );
    assert!(decl_identity_key(&ast, &sm, leaf, None).is_some());
    // An unnamed builtin template still fails closed.
    let unnamed_bt = ast.builder().builtin_template(
        tu,
        DeclName::EMPTY,
        crate::templ::builtins::MAKE_INTEGER_SEQ,
    );
    assert!(decl_identity_key(&ast, &sm, unnamed_bt, None).is_none());
}
