//! WP-5357. Signature expression forms used by the Itanium mangler.
use super::{parse, parse_with_standard};
use kiln_ast::decl::DeclKind;
use kiln_driver::{
    DeclIdentityMove, NamespaceRename, attributed_linkage_names,
    attributed_linkage_names_after_move, decl_identity_key,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

const SOURCE: &str = include_str!("families.cpp");
const NAMES: &[&str] = &[
    "f",
    "dyn",
    "cvt",
    "ptr",
    "old",
    "functional",
    "alloc",
    "drop",
    "invoke",
    "member",
    "negate",
    "sum",
    "size",
    "align",
    "fp",
    "number",
    "text",
    "ch",
    "flag",
    "nil",
    "element",
];

/// [temp.over.link], [dcl.type.decltype], [expr.cast] and [expr.unary].
/// Real calls force specializations. Require keys, ABI names and completed
/// attribution on both sides, including the direct `static_cast` reduction.
#[test]
fn expression_families_follow_a_namespace_move() {
    let post = SOURCE.replace("legacy", "acme");
    let images = Mutex::new(Vec::new());
    for (source, ns) in [(SOURCE, "legacy"), (post.as_str(), "acme")] {
        parse(source, true, |fe| {
            let before = attributed_linkage_names(fe, None);
            let ast = fe.ast;
            let projected = (ns == "legacy").then(|| {
                let old = ast
                    .lookup_local(
                        ast.tu,
                        kiln_ast::names::DeclName::ident(ast.symbols().get(ns).unwrap()),
                    )
                    .single()
                    .unwrap();
                let movement = DeclIdentityMove::new(
                    ast,
                    fe.sm,
                    NamespaceRename { from: &["legacy"], to: &["acme"] },
                    &[old],
                    &[],
                )
                .unwrap();
                attributed_linkage_names_after_move(fe, &movement)
            });
            let mut keys = BTreeMap::new();
            for name in NAMES {
                let qualified = format!("{ns}::{name}");
                let entity = |tu: &kiln_driver::TuLinkage| {
                    tu.entities
                        .iter()
                        .position(|e| *e.qualified_name == *qualified)
                        .unwrap_or_else(|| panic!("missing {qualified}"))
                };
                let i = entity(&before);
                let row = &before.entities[i];
                let key = row.key.as_ref().unwrap_or_else(|| panic!("no key for {qualified}"));
                let symbols = row.symbols.as_ref().unwrap_or_else(|x| panic!("{qualified}: {x:?}"));
                assert_eq!(symbols.len(), 1, "{qualified}");
                assert!(
                    symbols[0].attribution.is_ok(),
                    "{qualified}: {:?}",
                    symbols[0].attribution
                );
                let image_key = if let Some(tu) = &projected {
                    let image = &tu.entities[entity(tu)];
                    let names = image.symbols.as_ref().unwrap();
                    assert_eq!(names[0].name, symbols[0].name);
                    assert!(names[0].attribution.is_ok(), "{qualified}");
                    image.key.as_ref().unwrap()
                } else {
                    key
                };
                assert!(keys.insert(*name, image_key.clone()).is_none());
            }
            images.lock().unwrap().push(keys);
        });
    }
    let images = images.into_inner().unwrap();
    assert_eq!(images.len(), 4);
    for image in &images[1..] {
        for name in NAMES {
            assert_eq!(images[0][name], image[name], "{name}");
        }
    }
}

/// [temp.over.link], [expr.new], [expr.delete] and [expr.prim.req].
/// The operator, target type, operand position and literal contents each
/// survive even if the resulting types agree.
#[test]
fn otherwise_identical_overloads_distinguish_operands() {
    let forms = [
        "static_cast<int>(x)",
        "static_cast<long>(x)",
        "static_cast<int>(y)",
        "(int)x",
        "int(x)",
        "new T(x)",
        "new T(y)",
        "delete p",
        "delete[] p",
        "::delete p",
        "x + 1",
        "x - 1",
        "x += 1",
        "x -= 1",
        "x + 2",
        "-x",
        "+x",
        "sizeof(x)",
        "alignof(T)",
        "x + 0.25",
        "x + 0.5",
        "x + sizeof(\"ab\")",
        "x + sizeof(\"cd\")",
    ];
    for constraint in [false, true] {
        let source = forms.iter().map(|form| if constraint {
            format!("template<class T> void check(T x,T y,T* p) requires requires {{ {form}; }};")
        } else {
            format!("template<class T> auto check(T x,T y,T* p) -> decltype({form});")
        }).collect::<Vec<_>>().join("\n");
        check_overloads(&source, "c++20", &forms);
    }
}

fn check_overloads(source: &str, standard: &str, forms: &[&str]) {
    parse_with_standard(source, standard, true, |fe| {
        let ast = fe.ast;
        let mut keys = BTreeSet::new();
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            if n.kind() == DeclKind::FunctionTemplate
                && n.name().as_ident().is_some_and(|id| ast.symbols().as_str(id) == "check")
            {
                let form = forms[keys.len()];
                let key = decl_identity_key(ast, fe.sm, d, None)
                    .unwrap_or_else(|| panic!("missing key for {form}"));
                assert!(keys.insert(key), "duplicate key for {form}");
            }
        }
        assert_eq!(keys.len(), forms.len());
    });
}

/// [temp.over.link], [lex.string]. Before C++20 ordinary and UTF-8 literals
/// share their element type and bytes. A wide literal also changes type.
#[test]
fn ordinary_utf8_and_wide_literals_keep_their_encoding() {
    let forms = [r#"x + sizeof("ab")"#, r#"x + sizeof(u8"ab")"#, r#"x + sizeof(L"ab")"#];
    let source = r#"
        template<class T> auto check(T x) -> decltype(x + sizeof("ab"));
        template<class T> auto check(T x) -> decltype(x + sizeof(u8"ab"));
        template<class T> auto check(T x) -> decltype(x + sizeof(L"ab"));
    "#;
    check_overloads(source, "c++17", &forms);
}

/// [temp.over.link], [expr.prim.this]. Both references select the same
/// field through the same object type, with only one explicit object.
#[test]
fn implicit_and_explicit_this_keep_distinct_keys() {
    let source = "
        struct Holder {
            int m;
            template<class T> auto check(T x) -> decltype(x + m);
            template<class T> auto check(T x) -> decltype(x + this->m);
        };
    ";
    check_overloads(source, "c++17", &["x + m", "x + this->m"]);
}
