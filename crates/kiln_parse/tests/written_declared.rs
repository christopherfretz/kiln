//! The declaration introduced by a targeting name (spec/ast.md §18).
//! Downstream refactoring tooling needs it alongside the lookup target and
//! lexical holder, including when explicit instantiations reuse a specialization.

use std::collections::BTreeMap;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind::{
    self, CXXMethod, CXXRecord, Enum, Friend, Function, TypeAlias, Typedef, UsingDirective, Var,
};
use kiln_ast::ids::DeclId;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{
    ArgView,
    BuiltinType::{self, Bool, Char, Double, Float, Int, Long, LongDouble, Short, UInt},
};
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_UNRESOLVED,
    RefRole::{self, Elaborated, Redecl, SpecTarget},
    WrittenRef, WrittenRefId,
};
use kiln_diag::{DiagEngine, DiagId, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

const SOURCE: &str = include_str!("../../../tests/conformance/written_refs/declared-targets.cpp");

#[derive(Clone, Copy)]
enum Declared {
    AtToken(DeclKind),
    ElaboratedTag,
    FriendDecl,
    Instantiation(DeclKind, BuiltinType),
    Specialization(DeclKind, BuiltinType),
    PartialSpecialization,
    MemberInstantiation(DeclKind),
}

use Declared::{
    AtToken, ElaboratedTag, FriendDecl, Instantiation, MemberInstantiation, PartialSpecialization,
    Specialization,
};

type Case = (&'static str, RefRole, Option<&'static str>, Declared);

#[rustfmt::skip]
const CASES: &[Case] = &[
    ("function-definition", Redecl, Some("q"), AtToken(Function)),
    ("function-instantiation-id", SpecTarget, Some("kf"), Instantiation(Function, Int)),
    ("function-instantiation-deduced", SpecTarget, Some("kf"), Instantiation(Function, Short)),
    ("extern-function-instantiation-id", SpecTarget, Some("kf"), Instantiation(Function, Int)),
    ("extern-function-instantiation-deduced", SpecTarget, Some("kf"), Instantiation(Function, Short)),
    ("variable-instantiation", SpecTarget, Some("kv"), Instantiation(Var, Int)),
    ("class-instantiation", SpecTarget, Some("KT"), Instantiation(CXXRecord, Int)),
    ("member-instantiation", SpecTarget, None, MemberInstantiation(CXXMethod)),
    ("explicit-class-specialization", SpecTarget, Some("KT"), Specialization(CXXRecord, Char)),
    ("partial-class-specialization", SpecTarget, Some("KT"), PartialSpecialization),
    ("function-specialization", SpecTarget, Some("kf"), Specialization(Function, Double)),
    ("member-template-specialization", SpecTarget, Some("KT-tm"), Specialization(CXXMethod, Long)),
    ("friend-function", Elaborated, Some("fr"), FriendDecl),
    ("friend-template-owner", Elaborated, Some("fr"), FriendDecl),
    ("friend-global-function", Elaborated, Some("fr"), FriendDecl),
    ("friend-class", Elaborated, Some("S"), FriendDecl),
    ("friend-member", Elaborated, Some("S-m"), FriendDecl),
    ("dependent-friend-member", Elaborated, None, FriendDecl),
    ("dependent-friend-function", Elaborated, Some("fr"), FriendDecl),
    ("dependent-friend-template-id", Elaborated, Some("kf"), FriendDecl),
    ("friend-function-template", Elaborated, Some("kf"), FriendDecl),
    ("friend-explicit-template-id", Elaborated, Some("kf"), FriendDecl),
    ("member-definition", Redecl, Some("S-m"), AtToken(CXXMethod)),
    ("class-template-member-definition", Redecl, Some("KT-m"), AtToken(CXXMethod)),
    ("static-member-definition", Redecl, Some("S-data"), AtToken(Var)),
    ("class-head", Redecl, Some("Forward"), AtToken(CXXRecord)),
    ("nested-class-head", Redecl, Some("Nested"), AtToken(CXXRecord)),
    ("enum-head", Redecl, Some("E"), AtToken(Enum)),
    ("variable-definition", Redecl, Some("v"), AtToken(Var)),
    ("alias-function-definition", Redecl, Some("alias-q"), AtToken(Function)),
    ("alias-function-instantiation-id", SpecTarget, Some("kf"), Instantiation(Function, UInt)),
    ("alias-friend-function", Elaborated, Some("fr"), FriendDecl),
    ("udir-function-definition", Redecl, Some("udir-q"), AtToken(Function)),
    ("udir-function-instantiation-id", SpecTarget, Some("udir-kf"), Instantiation(Function, Int)),
    ("udir-friend-function", Elaborated, Some("udir-fr"), FriendDecl),
    ("unqualified-function-instantiation", SpecTarget, Some("kf"), Instantiation(Function, Bool)),
    ("unqualified-class-specialization", SpecTarget, Some("KT"), Specialization(CXXRecord, Bool)),
    ("unqualified-friend", Elaborated, Some("fr"), FriendDecl),
    ("unqualified-function-definition", Redecl, Some("plain-q"), AtToken(Function)),
    ("unqualified-variable-definition", Redecl, Some("plain-v"), AtToken(Var)),
    // Supplemental namespace lookup and unqualified redeclaration controls.
    ("alias-explicit-class-specialization", SpecTarget, Some("KT"), Specialization(CXXRecord, Float)),
    ("udir-explicit-class-specialization", SpecTarget, Some("udir-KT"), Specialization(CXXRecord, Float)),
    ("terminal-udir-class-specialization", SpecTarget, Some("KT"), Specialization(CXXRecord, LongDouble)),
    ("unqualified-function-prototype", Redecl, Some("prototype"), AtToken(Function)),
    ("unqualified-extern-variable", Redecl, Some("extern-var"), AtToken(Var)),
    ("unqualified-class-definition", Redecl, Some("plain-class"), AtToken(CXXRecord)),
    ("unqualified-enum-definition", Redecl, Some("plain-enum"), AtToken(Enum)),
    ("unqualified-class-template-definition", Redecl, Some("plain-template-class"), AtToken(CXXRecord)),
    ("unqualified-class-forward", Elaborated, Some("opaque-class"), AtToken(CXXRecord)),
    ("unqualified-opaque-enum", Elaborated, Some("opaque-enum"), AtToken(Enum)),
    ("unqualified-type-alias", Redecl, Some("type-alias"), AtToken(TypeAlias)),
    ("unqualified-typedef", Redecl, Some("typedef"), AtToken(Typedef)),
    ("alias-after-typedef", Redecl, Some("typedef"), AtToken(TypeAlias)),
    ("typedef-after-alias", Redecl, Some("type-alias"), AtToken(Typedef)),
    ("unqualified-alias-template", Redecl, Some("alias-template"), AtToken(TypeAlias)),
    ("friend-class-unqualified-template", Elaborated, Some("plain-class-friend"), FriendDecl),
    ("friend-class-template", Elaborated, Some("KT"), FriendDecl),
    ("friend-class-specialization", Elaborated, Some("KT"), FriendDecl),
    ("friend-class-dependent-member", Elaborated, None, FriendDecl),
    ("friend-class-simple-type", Elaborated, Some("S"), FriendDecl),
    ("friend-class-template-type", Elaborated, Some("KT"), FriendDecl),
    ("friend-class-dependent-type", Elaborated, None, FriendDecl),
    ("friend-returning-class", Elaborated, Some("returns-class"), FriendDecl),
    ("extern-member-class-instantiation", SpecTarget, None, MemberInstantiation(CXXRecord)),
    ("member-class-instantiation", SpecTarget, None, MemberInstantiation(CXXRecord)),
    ("elaborated-member-tag", Elaborated, Some("member-tag"), ElaboratedTag),
    ("elaborated-variable-tag", Elaborated, Some("variable-tag"), ElaboratedTag),
    ("elaborated-argument-tag", Elaborated, Some("argument-tag"), ElaboratedTag),
    ("elaborated-local-tag", Elaborated, Some("local-tag"), ElaboratedTag),
    ("friend-class-dependent-template", Elaborated, None, FriendDecl),
];

fn marked_offset(marker: &str) -> usize {
    SOURCE.find(marker).unwrap_or_else(|| panic!("missing marker {marker}")) + marker.len()
}

fn at(sm: &SourceManager, file: FileId, offset: usize) -> Loc {
    sm.loc(file, u32::try_from(offset).unwrap())
}

fn target_loc(sm: &SourceManager, file: FileId, label: &str) -> Loc {
    at(sm, file, marked_offset(&format!("/*target:{label}*/")))
}

fn check_qualifier(
    ast: &Ast,
    sm: &SourceManager,
    file: FileId,
    id: WrittenRefId,
    row: &WrittenRef,
    offset: usize,
    label: &str,
) {
    let before = &SOURCE[..offset];
    let line = before.rsplit('\n').next().unwrap();
    let Some(mark) = line.rfind("/*qual*/") else {
        assert_eq!(row.qualifier.link(), QualLink::None, "{label}");
        return;
    };
    let QualLink::Entry(q) = row.qualifier.link() else {
        panic!("{label}: missing qualifier entry");
    };
    let head = ast.written_refs.get(q);
    let expected = at(sm, file, offset - line.len() + mark + "/*qual*/".len());
    assert_eq!(head.role, RefRole::Nns, "{label}");
    assert_eq!(head.range.lo, expected, "{label}");
    assert_eq!(ast.written_refs.declared(q), None, "{label}: qualifier is a use");
    let via_directive = if label == "terminal-udir-class-specialization" {
        Some(id)
    } else if label.starts_with("udir-") {
        Some(q)
    } else {
        None
    };
    if let Some(id) = via_directive {
        let using = ast.written_refs.using_directive(id).expect("using-directive lookup");
        assert_eq!(ast.decls.get(using).kind(), UsingDirective, "{label}");
    }
}

fn check_declared(
    ast: &Ast,
    sm: &SourceManager,
    row: &WrittenRef,
    declared: DeclId,
    expected: Declared,
    label: &str,
) {
    let node = ast.decls.get(declared);
    match expected {
        AtToken(kind) => {
            assert_eq!(node.kind(), kind, "{label}");
            assert_eq!(node.loc(), row.range.lo, "{label}");
            assert_eq!(row.enclosing, Some(declared), "{label}");
            assert_eq!(row.entity, Some(ast.first(declared)), "{label}");
            assert_ne!(
                row.entity,
                Some(declared),
                "{label}: redeclaration and target are distinct"
            );
        }
        ElaboratedTag => {
            assert_eq!(node.kind(), CXXRecord, "{label}");
            assert_eq!(node.loc(), row.range.lo, "{label}");
            assert_eq!(row.entity, Some(ast.first(declared)), "{label}");
            assert_ne!(row.entity, Some(declared), "{label}");
            assert_ne!(row.enclosing, Some(declared), "{label}");
        }
        FriendDecl => {
            assert_eq!(node.kind(), Friend, "{label}");
            assert_eq!(
                sm.line_col(node.loc()).unwrap().line,
                sm.line_col(row.range.lo).unwrap().line,
                "{label}"
            );
            if label == "friend-class-unqualified-template" {
                let pattern = ast.decls.get(row.enclosing.unwrap());
                assert_eq!(pattern.kind(), CXXRecord, "{label}");
                assert_eq!(pattern.loc(), row.range.lo, "{label}");
            } else if label.starts_with("friend-class") {
                assert_eq!(row.enclosing, ast.decls.lexical_ctx(declared), "{label}");
                assert_ne!(row.enclosing, Some(declared), "{label}");
            } else {
                assert_eq!(row.enclosing, Some(declared), "{label}");
            }
        }
        Instantiation(kind, arg) | Specialization(kind, arg) => {
            assert_eq!(node.kind(), kind, "{label}");
            let (_, spec) = ast.spec_info(declared).expect("template specialization");
            assert_eq!(row.entity.map(|e| ast.first(e)), Some(ast.first(spec.template)), "{label}");
            let [arg0] = ast.types.args(spec.args) else {
                panic!("{label}: expected one specialization argument");
            };
            assert_eq!(arg0.view(), ArgView::Type(arg.qual_type()), "{label}");
            if matches!(expected, Specialization(..)) {
                assert_eq!(spec.kind, SpecKind::ExplicitSpecialization, "{label}");
                assert_eq!(node.loc(), row.range.lo, "{label}");
                assert_eq!(row.enclosing, Some(declared), "{label}");
            } else {
                assert!(
                    matches!(
                        spec.kind,
                        SpecKind::ExplicitInstantiationDefinition
                            | SpecKind::ExplicitInstantiationDeclaration
                    ),
                    "{label}"
                );
                // Matched explicit instantiations (classes, functions, and
                // variables) hold their written names on the directive's
                // declaration (spec/ast.md §18.3, WP-5011).
                assert_eq!(row.enclosing, Some(declared), "{label}");
                if kind == CXXRecord {
                    assert_eq!(node.loc(), row.range.lo, "{label}");
                }
            }
        }
        PartialSpecialization => {
            assert_eq!(node.kind(), CXXRecord, "{label}");
            assert_eq!(node.loc(), row.range.lo, "{label}");
            assert_eq!(row.enclosing, Some(declared), "{label}");
            let (_, spec) = ast.partial_spec_info(declared).expect("partial specialization");
            assert_eq!(row.entity, Some(ast.first(spec.template)), "{label}");
        }
        MemberInstantiation(kind) => {
            assert_eq!(node.kind(), kind, "{label}");
            assert_eq!(row.entity, Some(ast.first(declared)), "{label}");
            let (_, spec) = ast.member_spec_info(declared).expect("member specialization");
            // Matched explicit instantiations (member classes, member
            // functions, and static data members) hold their written names
            // on the directive's declaration (spec/ast.md §18.3, WP-5011).
            assert_eq!(row.enclosing, Some(declared), "{label}");
            if kind == CXXRecord {
                assert_eq!(ast.explicit_inst_qualifiers(declared).count(), 2, "{label}");
            } else {
                assert_eq!(spec.kind, SpecKind::ExplicitInstantiationDefinition, "{label}");
            }
        }
    }
}

fn check_cases(ast: &Ast, sm: &SourceManager, file: FileId) {
    let refs = &ast.written_refs;
    let mut owners = BTreeMap::new();
    assert_eq!(
        SOURCE.matches("/*ref:").count(),
        CASES.len(),
        "each marked name has an expectation"
    );
    for &(label, role, target, expected) in CASES {
        let offset = marked_offset(&format!("/*ref:{label}*/"));
        let location = at(sm, file, offset);
        let mut rows = refs.iter().filter(|(_, row)| row.range.lo == location);
        let (id, row) = rows.next().unwrap_or_else(|| panic!("{label}: missing written row"));
        assert!(rows.next().is_none(), "{label}: duplicate ordinary row");
        assert_eq!(row.role, role, "{label}");
        let end = SOURCE[offset..].find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap();
        assert_eq!(row.range.hi, at(sm, file, offset + end), "{label}");
        assert_eq!(row.flags & REF_UNRESOLVED, 0, "{label}");
        assert_eq!(
            row.flags & REF_DEPENDENT != 0,
            label.starts_with("dependent-") || label.starts_with("friend-class-dependent-"),
            "{label}"
        );
        if !matches!(expected, MemberInstantiation(_)) {
            assert_eq!(
                row.entity.map(|e| ast.decls.get(e).loc()),
                target.map(|name| target_loc(sm, file, name)),
                "{label}: lookup target"
            );
        }
        check_qualifier(ast, sm, file, id, row, offset, label);
        let declared =
            refs.declared(id).unwrap_or_else(|| panic!("{label}: missing declared owner"));
        check_declared(ast, sm, row, declared, expected, label);
        assert!(owners.insert(label, declared).is_none(), "{label}: repeated expectation");
    }

    // Both written directives have distinct redeclarations sharing one canonical specialization.
    assert_ne!(owners["function-instantiation-id"], owners["extern-function-instantiation-id"]);
    assert_eq!(
        ast.first(owners["function-instantiation-id"]),
        ast.first(owners["extern-function-instantiation-id"])
    );
    assert_ne!(
        owners["function-instantiation-deduced"],
        owners["extern-function-instantiation-deduced"]
    );
    assert_eq!(
        ast.first(owners["function-instantiation-deduced"]),
        ast.first(owners["extern-function-instantiation-deduced"])
    );
    assert_ne!(owners["member-class-instantiation"], owners["extern-member-class-instantiation"]);
    assert_eq!(
        ast.first(owners["member-class-instantiation"]),
        ast.first(owners["extern-member-class-instantiation"])
    );
    let fresh = at(sm, file, marked_offset("/*no-ref*/"));
    assert!(refs.iter().all(|(_, row)| row.range.lo != fresh));
    let return_type = at(sm, file, marked_offset("/*return-use*/"));
    let (id, row) = refs.iter().find(|(_, row)| row.range.lo == return_type).unwrap();
    assert_eq!(row.role, RefRole::Type);
    assert_eq!(refs.declared(id), None);
}

#[test]
fn targeting_names_link_to_the_written_declarations() {
    let sm = SourceManager::new();
    let file = sm.add_virtual("declared-targets.cpp", SOURCE.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let options = DiagOptions::default();
    let mut baseline = None;
    for keys in [false, true] {
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &options, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            decl_extents: true,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let errors: Vec<_> = sink.take().into_iter().filter(|d| d.level >= Level::Error).collect();
        assert!(errors.is_empty(), "keys={keys}: {errors:?}");
        let refs = &tu.ast.written_refs;
        assert_eq!(refs.subst_keys_on(), keys);
        check_cases(&tu.ast, &sm, file);
        let dump = refs.dump(&tu.ast, &sm, Some(file));
        if let Some(previous) = &baseline {
            assert_eq!(&dump, previous);
        }
        baseline = Some(dump);
    }
}

#[test]
fn verifier_reports_missing_duplicate_and_misowned_unqualified_redeclarations() {
    let sm = SourceManager::new();
    let file = sm.add_virtual("declared-targets.cpp", SOURCE.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let options = DiagOptions::default();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &options, sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        decl_extents: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let mut ast =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default())
            .ast;
    sink.take();
    let refs = &mut ast.written_refs;
    let find = |label| {
        let loc = at(&sm, file, marked_offset(label));
        refs.iter().find(|(_, row)| row.range.lo == loc).map(|(id, row)| (id, *row)).unwrap()
    };
    let (missing, _) = find("/*ref:unqualified-function-prototype*/");
    let (misowned, _) = find("/*ref:unqualified-enum-definition*/");
    let (_, duplicate) = find("/*ref:unqualified-type-alias*/");
    refs.set_role(missing, RefRole::Type);
    refs.set_declared(misowned, ast.tu);
    refs.push(duplicate).unwrap();

    Sema::for_target(ast, &engine, target).report_written_ref_faults();
    let diagnostics = sink.take();
    assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
    assert!(diagnostics.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
    for (marker, fault) in [
        ("/*ref:unqualified-function-prototype*/", "found 0"),
        ("/*ref:unqualified-enum-definition*/", "wrong written declaration"),
        ("/*ref:unqualified-type-alias*/", "found 2"),
    ] {
        let name = at(&sm, file, marked_offset(marker));
        assert!(
            diagnostics.iter().any(|d| d.span.lo == name && d.message.contains(fault)),
            "{marker}: {diagnostics:?}"
        );
    }
}

#[test]
fn elaborated_parameter_records_the_hidden_friends_redeclaration() {
    let source = include_str!(
        "../../../tests/conformance/temp.friend/qualified-friend-elaborated-param-refs.cpp"
    );
    let sm = SourceManager::new();
    let file = sm.add_virtual("friend-params.cpp", source.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let diag_options = DiagOptions::default();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &diag_options, sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx26,
        written_refs: true,
        decl_extents: true,
        verify_written_refs: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let ast =
        parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default()).ast;
    let diagnostics = sink.take();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let params = source.find("fs<>(struct MB *, struct MB *)").unwrap() + "fs<>(".len();
    let mut names = source[params..].match_indices("MB *");
    let ref_at = |offset| {
        let loc = at(&sm, file, params + offset);
        ast.written_refs.iter().find(|(_, row)| row.range.lo == loc).unwrap()
    };
    let (redecl_id, redecl) = ref_at(names.next().unwrap().0);
    let (type_id, type_ref) = ref_at(names.next().unwrap().0);
    let owner = ast.written_refs.declared(redecl_id).unwrap();
    assert_eq!(redecl.role, Elaborated);
    assert_eq!(ast.decls.get(owner).kind(), CXXRecord);
    assert_eq!(ast.decls.get(owner).loc(), redecl.range.lo);
    assert_ne!(ast.first(owner), owner);
    assert_eq!(redecl.entity, Some(ast.first(owner)));
    assert_eq!(type_ref.role, RefRole::Type);
    assert_eq!(type_ref.entity, redecl.entity);
    assert_eq!(ast.written_refs.declared(type_id), None);
}
