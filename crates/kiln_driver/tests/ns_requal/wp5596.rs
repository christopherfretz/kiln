//! WP-5596: a class that an elaborated-type-specifier first declares in a
//! class body is a lexical member of that class (`Ast::lexical_members`) and
//! stays in the member list of its namespace, so the names a view changes hold
//! it whatever the moved declaration is.

use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsRef};

use super::{lookup, name, ns, parse};

/// The moved declaration, its name, and every name its text declares in the
/// namespace.
const CARRIERS: &[(&str, &str, &[&str])] = &[
    ("struct S { struct E *p; };", "S", &["E", "S"]),
    ("struct S { struct E *p; } s;", "s", &["E", "S", "s"]),
    ("struct S { struct E *p; } s, *t;", "s", &["E", "S", "s"]),
    ("struct { struct E *p; } s;", "s", &["E", "s"]),
    ("typedef struct S { struct E *p; } T;", "T", &["E", "S", "T"]),
    ("typedef struct { struct E *p; } T;", "T", &["E", "T"]),
    ("using T = struct S { struct E *p; };", "T", &["E", "S", "T"]),
    ("using T = struct { struct E *p; };", "T", &["E", "T"]),
    ("struct S { struct N { struct E *p; } n; } s;", "s", &["E", "S", "s"]),
    (
        "struct S { struct { struct E *p; } n; union { struct F *q; }; } s;",
        "s",
        &["E", "F", "S", "s"],
    ),
    (
        "struct S { void m(struct E * = nullptr); int x = sizeof(struct F *); } s;",
        "s",
        &["E", "F", "S", "s"],
    ),
    (
        "struct S { static_assert(sizeof(struct E *) > 0); using U = struct F *; } s;",
        "s",
        &["E", "F", "S", "s"],
    ),
    ("void s(struct E *);", "s", &["E", "s"]),
    ("struct E *s;", "s", &["E", "s"]),
];

#[test]
fn wp5596_carried_names_hold_the_classes_of_every_carrier() {
    for &(text, moved, names) in CARRIERS {
        let uses = if names.contains(&"F") { "void h(E *); void i(F *);" } else { "void h(E *);" };
        let src = format!("namespace a {{ {text} struct Other; {uses} }}\nnamespace n {{ }}\n");
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let a = NsRef::Real(ns(ast, &["a"]));
            let n = NsRef::Real(ns(ast, &["n"]));
            let d = lookup(ast, ns(ast, &["a"]), moved);
            let h = lookup(ast, ns(ast, &["a"]), "h");
            let removed = [(a, d)];
            let added = [(n, d)];
            for add in [&added[..], &[]] {
                let cf = NsCounterfactual { remove: &removed, add, ..NsCounterfactual::NONE };
                let view = NamespaceLookupAt::new(ast, fe.sm, &cf).unwrap();
                let missing: Vec<&str> =
                    names.iter().copied().filter(|x| !view.name_in_delta(name(ast, x))).collect();
                assert!(missing.is_empty(), "{text}: not in the delta: {missing:?}");
                assert!(!view.name_in_delta(name(ast, "Other")), "{text}: Other");
                assert!(!view.name_in_delta(name(ast, "h")), "{text}: h");
                // `h` names `E`, which the edit takes away.
                assert!(!view.decl_stable(h), "{text}: h is stable");
            }
        });
    }
}
