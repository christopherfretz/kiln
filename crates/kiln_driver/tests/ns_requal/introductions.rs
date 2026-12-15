//! Positional introductions under [namespace.qual], [namespace.memdef]/3
//! and [dcl.meaning]. Using-declarations follow [namespace.udecl].

use kiln_ast::lookup::NsLookupResult;
use kiln_driver::{
    NamespaceIntroduction, NamespaceIntroductionKind as Kind,
    NamespaceIntroductionVisibility as Visibility, NamespacePrimaryVisibility,
    namespace_introductions,
};

use super::*;

fn rows_named(rows: &[NamespaceIntroduction], name: DeclName) -> Vec<&NamespaceIntroduction> {
    rows.iter().filter(|row| row.name == name).collect()
}

fn spelling<'a>(fe: &'a FrontEnd<'_, '_>, row: &NamespaceIntroduction) -> &'a str {
    let (file, lo) = fe.sm.offset_of(row.begin).unwrap();
    let (end_file, hi) = fe.sm.offset_of(row.end.unwrap()).unwrap();
    assert_eq!(file, row.file);
    assert_eq!(file, end_file);
    &fe.sm.text(file)[lo as usize..hi as usize]
}

#[test]
fn function_redeclarations_have_exact_positional_introductions() {
    let src = r"
namespace llvm {
struct Error { friend int wrap(Error); };
struct Align { friend bool operator<(Align, Align); };
struct Hidden { friend int hidden(Hidden); };
template <class T> int holder(T);
template <class T> int holder(T t) { return 0; }
int wrap(Error);
bool operator<(Align, Align);
int wrap(Error) { return 0; }
void local() { int block(int); }
int block(int);
template <> int holder<int>(int);
template int holder<char>(char);
extern template int holder<long>(long);
#define NAME macro_fn
int NAME();
}
";
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let llvm = ns(ast, &["llvm"]);
            let path = [ast.symbols().intern("llvm")];
            let lookup = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let rows = namespace_introductions(ast, fe.sm).unwrap();
            assert_eq!(rows.len(), 15, "{rows:#?}");
            assert!(rows.iter().all(|row| row.namespace == llvm));

            let wrap = name(ast, "wrap");
            let wrap_rows = rows_named(&rows, wrap);
            assert_eq!(wrap_rows.len(), 3);
            assert!(wrap_rows.iter().all(|row| row.entity == wrap_rows[0].entity));
            assert_eq!(wrap_rows[0].visible, Visibility::FriendOnly);
            assert!(!wrap_rows[0].first_in_unit);
            assert_eq!(wrap_rows[0].name_kinds, Some(vec![]));
            for (i, row) in wrap_rows[1..].iter().enumerate() {
                assert_eq!(row.visible, Visibility::Member);
                assert_eq!(row.first_in_unit, i == 0);
                assert_eq!(row.name_kinds, Some(vec![DeclKind::Function]));
                let result = lookup
                    .lookup(row.end.unwrap(), row.decl, &path, true, wrap, LookupKind::Ordinary)
                    .unwrap()
                    .unwrap();
                let NsLookupResult::Found(entries) = result.found else {
                    panic!("{result:?}");
                };
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].found, row.decl);
            }

            let operator = rows.iter().find(|row| row.name.as_ident().is_none()).unwrap().name;
            let operator_rows = rows_named(&rows, operator);
            assert_eq!(operator_rows.len(), 2);
            assert_eq!(operator_rows[0].visible, Visibility::FriendOnly);
            assert_eq!(operator_rows[1].visible, Visibility::Member);
            assert_eq!(spelling(fe, operator_rows[1]), "bool operator<(Align, Align);");

            let block = rows_named(&rows, name(ast, "block"));
            assert_eq!(block.len(), 2);
            assert_eq!(block[0].visible, Visibility::BlockScope);
            assert!(!block[0].first_in_unit);
            assert_eq!(block[1].visible, Visibility::Member);
            assert!(block[1].first_in_unit);

            let hidden = rows_named(&rows, name(ast, "hidden"));
            assert_eq!(hidden.len(), 1);
            assert_eq!(hidden[0].visible, Visibility::FriendOnly);
            assert!(!hidden[0].first_in_unit);

            check_template_introductions(ast, &lookup, &path, &rows, wrap);

            let macro_rows = rows_named(&rows, name(ast, "macro_fn"));
            assert_eq!(macro_rows.len(), 1);
            assert_eq!(macro_rows[0].visible, Visibility::MacroSpelled);
            assert_eq!(macro_rows[0].end, None);
            assert!(!macro_rows[0].first_in_unit);
            let (file, lo) = fe.sm.offset_of(macro_rows[0].begin).unwrap();
            assert_eq!(file, macro_rows[0].file);
            assert!(fe.sm.text(file)[lo as usize..].starts_with("int NAME();"));
        });
    }
}

#[test]
fn namespace_reopenings_are_looked_up_at_each_site() {
    let src =
        "namespace lib { int first(); }\n#include \"middle.h\"\nnamespace lib { int last(); }\n";
    let scratch = Scratch::new();
    scratch.write("middle.h", "namespace lib { int middle(); }\n");
    let path = scratch.write("test.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let lib = ns(ast, &["lib"]);
            let openings: Vec<_> = ast.redecls_of(lib).collect();
            let [third, second, first] = openings.as_slice() else { panic!("{openings:?}") };
            let rows = namespace_introductions(ast, fe.sm).unwrap();
            let [early, middle, late] = rows.as_slice() else { panic!("{rows:?}") };
            let lookup = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            for (row, opening) in [(late, third), (early, first), (middle, second)] {
                assert_eq!(row.namespace, lib);
                assert_eq!(row.visible, Visibility::Member);
                let answer = lookup
                    .lookup(
                        row.end.unwrap(),
                        row.decl,
                        &[],
                        true,
                        name(ast, "lib"),
                        LookupKind::Nested,
                    )
                    .unwrap()
                    .unwrap();
                let [entry] = answer.found.entries() else { panic!("{answer:?}") };
                assert_eq!(entry.found, *opening);
            }
        });
    }
}

// [temp.expl.spec] and [temp.explicit] are separate written declaration roles.
fn check_template_introductions(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    path: &[Symbol],
    rows: &[NamespaceIntroduction],
    wrap: DeclName,
) {
    let named = rows_named(rows, name(ast, "holder"));
    let [declaration, definition, specialization, instantiation, extern_instantiation] =
        named.as_slice()
    else {
        panic!("{named:?}");
    };
    assert_eq!(declaration.kind, Kind::FunctionTemplate);
    assert_eq!(definition.kind, Kind::FunctionTemplate);
    assert_eq!(declaration.entity, definition.entity);
    assert_eq!(declaration.visible, Visibility::Member);
    assert_eq!(definition.visible, Visibility::Member);
    assert!(declaration.first_in_unit);
    assert!(!definition.first_in_unit);
    assert!(
        lookup
            .lookup(
                definition.end.unwrap(),
                definition.decl,
                path,
                true,
                wrap,
                LookupKind::Ordinary
            )
            .unwrap()
            .unwrap()
            .found
            .is_not_found()
    );
    assert_eq!(specialization.kind, Kind::Function);
    assert_eq!(
        specialization.visible,
        Visibility::ExplicitSpecialization {
            primary: declaration.entity,
            primary_visible: NamespacePrimaryVisibility::Visible,
        }
    );
    assert!(!specialization.first_in_unit);
    let result = lookup
        .lookup(
            specialization.end.unwrap(),
            specialization.decl,
            path,
            true,
            specialization.name,
            LookupKind::Ordinary,
        )
        .unwrap()
        .unwrap();
    let NsLookupResult::Found(entries) = result.found else { panic!("{result:?}") };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].found, definition.decl);
    assert_ne!(declaration.entity, specialization.entity);
    assert_eq!(specialization.name_kinds, Some(vec![DeclKind::FunctionTemplate]));
    for row in [instantiation, extern_instantiation] {
        assert_eq!(row.visible, Visibility::NotVisible);
        assert!(!row.first_in_unit);
    }
}

#[test]
fn deduction_guides_have_no_introduction_rows() {
    // [temp.deduct.guide]/1: neither form is a function found by name lookup.
    let src = r"
namespace P {
template <class T> struct G { G(T); };
template <class T> G(T) -> G<T>;
G(const char*) -> G<long>;
}
";
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let guides: Vec<_> = ast
                .decl_extents
                .iter()
                .map(|(decl, _)| ast.decls.get(decl))
                .filter(|decl| decl.name().kind() == kiln_ast::names::DeclNameKind::DeductionGuide)
                .map(kiln_ast::decl::DeclNode::kind)
                .collect();
            assert!(guides.contains(&DeclKind::CXXDeductionGuide), "{guides:?}");
            assert!(guides.contains(&DeclKind::FunctionTemplate), "{guides:?}");
            let rows = namespace_introductions(ast, fe.sm).unwrap();
            assert!(rows.is_empty(), "{rows:#?}");
        });
    }
}

#[test]
fn first_introduction_is_per_namespace_for_c_linkage() {
    // [dcl.link]/7: these declarations share one entity across namespaces.
    let src = r#"
extern "C" int c1(int);
namespace A { extern "C" int c1(int); }
namespace B { extern "C" int c1(int); }
namespace B { extern "C" int c1(int); }
"#;
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let rows = namespace_introductions(ast, fe.sm).unwrap();
            let [in_a, first_in_b, second_in_b] = rows.as_slice() else { panic!("{rows:#?}") };
            for (row, namespace, first) in
                [(in_a, "A", true), (first_in_b, "B", true), (second_in_b, "B", false)]
            {
                assert_eq!(row.name, name(ast, "c1"));
                assert_eq!(row.entity, in_a.entity);
                assert_eq!(row.namespace, ns(ast, &[namespace]));
                assert_eq!(row.visible, Visibility::Member);
                assert_eq!(row.first_in_unit, first);
            }
        });
    }
}

#[test]
fn using_shadow_kinds_and_inline_namespace_lookup_are_positional() {
    parse(
        r"
namespace donor {
  struct paired {};
  int paired(int);
  int item;
  template<class> struct Box {};
  namespace Target {}
  namespace alias = Target;
  int via(int);
}
namespace lib {
  using namespace donor;
  struct Friend {
    friend int via(Friend);
    friend int alias(Friend);
  };
  using donor::paired;
  using donor::item;
  using donor::Box;
  using donor::item, donor::Box;
  int via(long);
  inline namespace version { int via(char); }
}
",
        |fe, _, _| {
            let ast = fe.ast;
            let lib = ns(ast, &["lib"]);
            let version = ns(ast, &["lib", "version"]);
            let rows = namespace_introductions(ast, fe.sm).unwrap();

            let paired = rows_named(&rows, name(ast, "paired"));
            assert_eq!(paired.len(), 2);
            let using = paired[1];
            assert_eq!(using.namespace, lib);
            assert_eq!(using.kind, Kind::Using);
            assert_eq!(using.visible, Visibility::Member);
            assert!(using.first_in_unit);
            assert_eq!(using.name_kinds, Some(vec![DeclKind::CXXRecord, DeclKind::Function]));
            let lookup = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let result = lookup
                .lookup(
                    using.end.unwrap(),
                    using.decl,
                    &[ast.symbols().intern("lib")],
                    true,
                    using.name,
                    LookupKind::All,
                )
                .unwrap()
                .unwrap();
            assert!(result.found.is_found(), "{result:?}");
            assert!(
                result
                    .found
                    .entries()
                    .iter()
                    .any(|e| ast.shadow_using(e.found) == Some(using.decl))
            );

            for (text, expect) in [("item", DeclKind::Var), ("Box", DeclKind::ClassTemplate)] {
                let named = rows_named(&rows, name(ast, text));
                assert_eq!(named.len(), 2);
                assert!(named.iter().all(|row| row.kind == Kind::Using));
                // The finished table retains the newer shadow. Exact lookup
                // at the earlier using-declaration refuses that missing evidence.
                assert_eq!(named[0].visible, Visibility::Unproven, "{text}: {named:?}");
                assert_eq!(named[0].name_kinds, None);
                assert!(!named[0].first_in_unit);
                assert_eq!(named[1].visible, Visibility::Member);
                assert_eq!(named[1].name_kinds, Some(vec![expect]));
                assert!(named[1].first_in_unit);
            }

            let alias = rows_named(&rows, name(ast, "alias"));
            assert_eq!(alias.len(), 1);
            assert_eq!(alias[0].visible, Visibility::FriendOnly);
            assert_eq!(alias[0].name_kinds, Some(vec![DeclKind::NamespaceAlias]));

            let via = rows_named(&rows, name(ast, "via"));
            assert_eq!(via.len(), 4);
            assert_eq!(via[1].visible, Visibility::FriendOnly);
            assert_eq!(via[1].name_kinds, Some(vec![DeclKind::Function]));
            assert_eq!(via[2].namespace, lib);
            assert_eq!(via[2].visible, Visibility::Member);
            assert_eq!(via[3].namespace, version);
            assert_eq!(via[3].visible, Visibility::Member);
        },
    );
}
