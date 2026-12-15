//! In-place namespace-declarator certification inside braced `extern "C++"`
//! blocks (`[dcl.link]/4`) and for functions also declared as friends
//! (`[class.friend]`, `[namespace.memdef]/2-3`).

use std::ops::Range;

use kiln_ast::decl::DeclKind;
use kiln_driver::{
    InPlaceMemberDeclaratorEdit, MemberDeclaratorForm, respell_member_declarator_in_place,
    respell_namespace_declarator_admissible, respell_namespace_declarator_in_place,
    respell_out_of_line_in_place,
};
use kiln_source::Span;

use super::member::clang;
use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

const EXTERN_CXX_WHOLE_OPENING_CASES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "outer-extern-cxx-and-def-inside",
        "\
extern \"C++\" {
  namespace legacy::route {
    int f(int);
    struct Widget { int get(); };
  }
  int legacy::route::f(int x) { return x + 10; }
  int legacy::route::Widget::get() { return 31; }
}
",
        "legacy::route::f",
        "legacy::route::Widget::get",
        "route",
    ),
    (
        "nested-extern-cxx-around-opening-and-def-outside",
        "\
extern \"C++\" {
  extern \"C++\" {
    namespace legacy::route {
      int f(int);
      struct Widget { int get(); };
    }
  }
}
int legacy::route::f(int x) { return x + 10; }
int legacy::route::Widget::get() { return 31; }
",
        "legacy::route::f",
        "legacy::route::Widget::get",
        "route",
    ),
    (
        "inner-extern-cxx-around-nested-ns-and-def",
        "\
namespace legacy {
  extern \"C++\" {
    namespace route {
      int f(int);
      struct Widget { int get(); };
    }
  }
  extern \"C++\" {
    int route::f(int x) { return x + 10; }
    int route::Widget::get() { return 31; }
  }
}
",
        "route::f",
        "route::Widget::get",
        "route",
    ),
];

const LINKAGE_AND_TEMPLATE_REFUSAL_CASES: &[(&str, &str, &str, &str, RequalReason)] = &[
    (
        "def-in-extern-c",
        "\
namespace legacy::route { extern \"C\" int f(); }
extern \"C\" {
  int legacy::route::f() { return 7; }
}
",
        "legacy",
        "legacy::route::f",
        RequalReason::NoEvidence,
    ),
    (
        "def-in-c-then-cxx",
        "\
namespace legacy::route { int f(); }
extern \"C\" {
  extern \"C++\" {
    int legacy::route::f() { return 7; }
  }
}
",
        "legacy",
        "legacy::route::f",
        RequalReason::NoEvidence,
    ),
    (
        "def-in-cxx-then-c",
        "\
namespace legacy::route { extern \"C\" int f(); }
extern \"C++\" {
  extern \"C\" {
    int legacy::route::f() { return 7; }
  }
}
",
        "legacy",
        "legacy::route::f",
        RequalReason::NoEvidence,
    ),
    (
        "opening-in-extern-c",
        "\
extern \"C\" {
  namespace legacy::route { int f(); }
}
int legacy::route::f() { return 7; }
",
        "legacy",
        "legacy::route::f",
        RequalReason::UnsupportedForm,
    ),
    (
        "nested-in-extern-c-select-nested",
        "\
namespace legacy {
  extern \"C\" {
    namespace route { int f(); }
  }
}
int legacy::route::f() { return 7; }
",
        "route",
        "legacy::route::f",
        RequalReason::UnsupportedForm,
    ),
    (
        "nested-in-extern-c-select-root",
        "\
namespace legacy {
  extern \"C\" {
    namespace route { int f(); }
  }
}
int legacy::route::f() { return 7; }
",
        "legacy",
        "legacy::route::f",
        RequalReason::QualifierUnstable,
    ),
    (
        "opening-in-export",
        "\
export module m;
export {
  namespace legacy::route { int f(); }
}
int legacy::route::f() { return 7; }
",
        "legacy",
        "legacy::route::f",
        RequalReason::UnsupportedForm,
    ),
    (
        "def-in-export",
        "\
export module m;
namespace legacy::route { export int f(); }
export {
  int legacy::route::f() { return 7; }
}
",
        "legacy",
        "legacy::route::f",
        RequalReason::NoEvidence,
    ),
    (
        "def-in-retained-extern-cxx",
        "\
namespace legacy { namespace route { int f(); } }
namespace legacy {
  extern \"C++\" {
    int route::f() { return 7; }
  }
}
",
        "legacy",
        "route::f",
        RequalReason::QualifierUnstable,
    ),
    (
        "template-in-extern-cxx",
        "\
extern \"C++\" {
  namespace legacy::route { template<class T> T f(T); }
  template<class T> T legacy::route::f(T x) { return x; }
}
",
        "legacy",
        "legacy::route::f",
        RequalReason::UnsupportedForm,
    ),
];

const CERTIFIED_FRIEND_CASES: &[(&str, &str, &str)] = &[
    (
        "decl-then-friend-then-def",
        "\
namespace legacy::route {
  int f();
  class Box {
    int secret = 19;
    friend int f();
  };
}
int legacy::route::f() { return Box{}.secret; }
",
        "acme::route::f() == 19",
    ),
    (
        "friend-first-then-ordinary-decl-then-def",
        "\
namespace legacy::route {
  class Box {
    int secret = 23;
    friend int f();
  };
  int f();
}
int legacy::route::f() { return Box{}.secret; }
",
        "acme::route::f() == 23",
    ),
    (
        "decl-then-def-then-friend-in-selected-reopening",
        "\
namespace legacy::route {
  int f();
}
int legacy::route::f() { return 29; }
namespace legacy::route {
  class Box {
    int secret = 29;
    friend int f();
  };
}
",
        "acme::route::f() == 29",
    ),
    (
        "nested-class-friend-in-moved-opening",
        "\
namespace legacy::route {
  int f();
  struct Outer {
    class Inner {
      int secret = 31;
      friend int f();
    };
  };
}
int legacy::route::f() { return Outer::Inner{}.secret; }
",
        "acme::route::f() == 31",
    ),
    (
        "class-template-friend-instantiated-in-body",
        "\
namespace legacy::route {
  int f();
  template<class T>
  class Box {
    T secret = 37;
    friend int f();
  };
}
int legacy::route::f() { return Box<int>{}.secret; }
",
        "acme::route::f() == 37",
    ),
    (
        "explicit-class-spec-friend-in-moved-opening",
        "\
namespace legacy::route {
  int f();
  template<class T> class Box {};
  template<>
  class Box<int> {
    int secret = 41;
    friend int f();
  };
}
int legacy::route::f() { return Box<int>{}.secret; }
",
        "acme::route::f() == 41",
    ),
    (
        "friend-definition-of-ordinary-sibling-overload",
        "\
namespace legacy::route {
  class Box;
  int f(Box);
  class Box {
    int secret = 43;
    friend int f(Box b) { return b.secret; }
  };
  int f(int);
}
int legacy::route::f(int x) { return x + f(Box{}); }
",
        "acme::route::f(4) == 47",
    ),
    (
        "hidden-friend-definition-of-sibling-overload",
        "\
namespace legacy::route {
  class Box {
    int secret = 53;
    friend int f(Box b) { return b.secret; }
  };
  int f(int);
}
int legacy::route::f(int x) { return x + f(Box{}); }
",
        "acme::route::f(6) == 59",
    ),
    (
        "combined-extern-cxx-and-friend",
        "\
extern \"C++\" {
  namespace legacy::route {
    class Box {
      int secret = 61;
      friend int f();
    };
    int f();
  }
  int legacy::route::f() { return Box{}.secret; }
}
",
        "acme::route::f() == 61",
    ),
];

const RETAINED_FRIEND_SRC: &str = "\
namespace legacy::route { int f(); }
namespace legacy::route {
  class RetainedBox {
    int secret = 7;
    friend int f();
  };
}
int legacy::route::f() { return RetainedBox{}.secret; }
";

const UNSOUND_FRIEND_CASES: &[(&str, &str, usize, RequalReason)] = &[
    ("retained-friend", RETAINED_FRIEND_SRC, 0, RequalReason::QualifierUnstable),
    (
        "external-qualified-friend",
        "\
namespace legacy::route { int f(); }
class Outsider {
  int secret = 7;
  friend int legacy::route::f();
};
int legacy::route::f() { return Outsider{}.secret; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "moved-qualified-friend",
        "\
namespace legacy::route {
  int f();
  class Box {
    int secret = 7;
    friend int legacy::route::f();
  };
}
int legacy::route::f() { return Box{}.secret; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "out-of-line-class-friend",
        "\
namespace legacy::route {
  class Box;
  int f();
}
class legacy::route::Box {
  int secret = 7;
  friend int f();
};
int legacy::route::f() { return Box{}.secret; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "split-class-friend",
        "\
namespace legacy::route { class Box; }
namespace legacy::route {
  int f();
  class Box {
    int secret = 7;
    friend int f();
  };
}
int legacy::route::f() { return Box{}.secret; }
",
        1,
        RequalReason::QualifierUnstable,
    ),
    (
        "unmoved-friend-def",
        "\
namespace legacy::route {
  class Box;
  int f(Box);
  int f(int);
}
namespace legacy::route {
  class Box {
    int secret = 7;
    friend int f(Box b) { return b.secret; }
  };
}
int legacy::route::f(int x) { return x; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "kept-template-inst-friend",
        "\
namespace legacy::route {
  int f();
  template<class T>
  class Box {
    int secret = 7;
    friend int f();
  };
}
extern template class legacy::route::Box<long>;
int legacy::route::f() { return Box<int>{}.secret; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "kept-explicit-spec-friend",
        "\
namespace legacy::route {
  int f();
  template<class T> class Box { friend int f(); };
}
template<> class legacy::route::Box<int> { friend int f(); };
int legacy::route::f() { return 7; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "extern-c-class-friend",
        "\
namespace legacy::route {
  extern \"C\" int f();
  extern \"C\" {
    class Box { friend int f(); };
  }
}
int legacy::route::f() { return 7; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "local-class-friend",
        "\
namespace legacy::route {
  int f();
  inline void helper() {
    extern int f();
    struct Local { friend int f(); };
  }
}
int legacy::route::f() { return 7; }
",
        0,
        RequalReason::QualifierUnstable,
    ),
    (
        "template-friend",
        "\
namespace legacy::route {
  template<class T> T f(T);
  class Box {
    template<class T> friend T f(T);
  };
}
template<class T> T legacy::route::f(T x) { return x; }
",
        0,
        RequalReason::UnsupportedForm,
    ),
];

fn apply_namespace_edit(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    openings: &[DeclId],
    new_root: &str,
    form: MemberDeclaratorForm,
    fix: InPlaceMemberDeclaratorEdit,
) -> String {
    let ast = fe.ast;
    let byte = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    let range = |span: Span| byte(span.lo)..byte(span.hi);
    let edit = fix.declarator;
    let id = range(edit.declarator_id);
    let replace = range(fix.replace_namespace);
    assert_eq!(replace.start, id.start);
    assert!(replace.end < id.end);
    let namespace = edit
        .namespace_prefix
        .iter()
        .map(|s| s.as_str(ast.symbols()))
        .collect::<Vec<_>>()
        .join("::");
    let rooted = if form == Unrooted { "" } else { "::" };
    let mut declarator = format!("{rooted}{namespace}::{}", &source[replace.end..id.end]);
    if form == ParenthesizedRooted {
        declarator = format!("({declarator})");
    }
    let mut replacements: Vec<(Range<usize>, String)> = vec![(id, declarator)];
    let mut seen_roots = std::collections::HashSet::new();
    for &op in openings {
        let mut cur = ast.namespace_def(op).unwrap();
        loop {
            let mut parent = cur.parent;
            while ast.decls.get(parent).kind() == DeclKind::LinkageSpec {
                let Some(next) = ast.decls.lexical_ctx(parent) else { break };
                parent = next;
            }
            if parent == ast.tu {
                break;
            }
            cur = ast.namespace_def(parent).unwrap();
        }
        if seen_roots.insert(cur.decl) {
            replacements.push((range(cur.name.unwrap()), new_root.to_owned()));
        }
    }
    if let Some((ty, insert)) = edit.trailing_return {
        assert_eq!(form, TrailingReturn);
        let ty = range(ty);
        let insert = byte(insert);
        replacements.push((insert..insert, format!(" -> {}", &source[ty.clone()])));
        replacements.push((ty, "auto".to_owned()));
    } else {
        assert_ne!(form, TrailingReturn);
    }
    replacements.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    let mut previous = source.len();
    for (range, text) in replacements {
        assert!(range.end <= previous, "overlapping edits: {range:?} vs {previous}");
        previous = range.start;
        edited.replace_range(range, &text);
    }
    edited
}

fn legacy_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let ast = fe.ast;
    let legacy = ast.symbols().intern("legacy");
    ast.namespace_defs()
        .filter(|d| ast.decls.get(d.decl).name().as_ident() == Some(legacy))
        .map(|d| d.decl)
        .collect()
}

/// `[dcl.link]/4`: a braced `extern "C++" { }` block is transparent to name
/// lookup and preserves default C++ language linkage. Out-of-line function and
/// variable definitions inside a braced `extern "C++" { }` block certify in
/// every supported in-place form, matching the identity view.
#[test]
fn in_place_extern_cxx_block_around_definitions_certifies_and_runs() {
    let source = "\
template<class T> struct Box { int value; };
namespace legacy::route {
  Box<int> make(int);
  int plain(int);
  extern int counter;
}
extern \"C++\" {
  Box<int> legacy::route::make(int x) { return {x + 1}; }
  int legacy::route::plain(int x) { return x + 2; }
  int legacy::route::counter = 21;
}
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let route = ast.symbols().intern("route");
            let chosen = opening(fe, "main.cpp", "legacy");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let make_id = row(fe, source, "legacy::route::make");
            let plain_id = row(fe, source, "legacy::route::plain");
            let counter_id = row(fe, source, "legacy::route::counter");
            assert_eq!(
                respell_out_of_line_in_place(&session, make_id, &[chosen], acme),
                Err(RequalReason::QualifierGlues),
            );
            assert_eq!(
                respell_out_of_line_in_place(&session, plain_id, &[chosen], acme),
                Ok(vec![acme, route]),
            );
            assert_eq!(
                respell_out_of_line_in_place(&session, counter_id, &[chosen], acme),
                Ok(vec![acme, route]),
            );
            assert_eq!(
                respell_namespace_declarator_in_place(
                    &session,
                    counter_id,
                    &[chosen],
                    acme,
                    TrailingReturn,
                ),
                Err(RequalReason::TrailingReturnForm),
            );

            let target = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "route")));
            for (declarator, id, is_var) in [
                ("legacy::route::make", make_id, false),
                ("legacy::route::plain", plain_id, false),
                ("legacy::route::counter", counter_id, true),
            ] {
                for form in FORMS {
                    if is_var && form == TrailingReturn {
                        continue;
                    }
                    assert!(
                        respell_namespace_declarator_admissible(&session, id, 2, target, form)
                            .is_ok(),
                        "c{compat} identity {declarator} {form:?}"
                    );
                    let fix =
                        respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form)
                            .unwrap_or_else(|r| {
                                panic!("c{compat} in-place {declarator} {form:?}: {r:?}")
                            });
                    assert_eq!(fix.declarator.namespace_prefix, [acme, route]);
                    let mut edited = apply_namespace_edit(fe, source, &[chosen], "acme", form, fix);
                    for other in
                        ["legacy::route::make", "legacy::route::plain", "legacy::route::counter"]
                    {
                        if other != declarator {
                            edited = edited.replace(other, &other.replace("legacy::", "acme::"));
                        }
                    }
                    let program = format!(
                        "{edited}\nint main() {{\n\
                         return !(acme::route::make(6).value == 7\n\
                             && acme::route::plain(5) == 7\n\
                             && acme::route::counter == 21);\n\
                         }}"
                    );
                    clang(&sources, compat, &program, None);
                }
            }
        });
    }
}

/// `[dcl.link]/4`, `[namespace.memdef]/2`: whole-opening renames inside braced
/// `extern "C++" { }` blocks (top-level, nested `extern "C++"`, and nested
/// namespace inside `extern "C++"`) certify for namespace and class members.
#[test]
fn in_place_whole_opening_inside_extern_cxx_certifies_and_runs() {
    for &(label, source, fn_decl, mem_decl, select_name) in EXTERN_CXX_WHOLE_OPENING_CASES {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let route = ast.symbols().intern("route");
                let chosen = opening(fe, "main.cpp", select_name);
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let fn_id = row(fe, source, fn_decl);
                let mem_id = row(fe, source, mem_decl);

                assert_eq!(
                    respell_out_of_line_in_place(&session, fn_id, &[chosen], acme),
                    Ok(vec![acme, route]),
                    "c{compat} {label} bare rooted"
                );
                for form in FORMS {
                    let fn_fix = respell_namespace_declarator_in_place(
                        &session,
                        fn_id,
                        &[chosen],
                        acme,
                        form,
                    )
                    .unwrap_or_else(|r| panic!("c{compat} {label} fn {form:?}: {r:?}"));
                    assert_eq!(fn_fix.declarator.namespace_prefix, [acme, route]);
                    let mem_fix = respell_member_declarator_in_place(
                        &session,
                        mem_id,
                        &[chosen],
                        acme,
                        form,
                    )
                    .unwrap_or_else(|r| panic!("c{compat} {label} mem {form:?}: {r:?}"));
                    assert_eq!(mem_fix.declarator.namespace_prefix, [acme, route]);

                    let edited = apply_namespace_edit(fe, source, &[chosen], "acme", form, fn_fix)
                        .replace("legacy::route::Widget::get", "acme::route::Widget::get");
                    let program = format!(
                        "{edited}\nint main() {{\n\
                         return !(acme::route::f(5) == 15 && acme::route::Widget{{}}.get() == 31);\n\
                         }}"
                    );
                    clang(&sources, compat, &program, None);
                }
            });
        }
    }
}

/// `[dcl.link]/4, /6`, `[dcl.meaning]`: `extern "C"`, mixed `extern "C"` +
/// `extern "C++"`, `export`, retained-opening `extern "C++"`, unrooted
/// shadows, and in-place templates remain refused with exact reasons.
#[test]
fn in_place_extern_c_export_retained_and_template_refusals() {
    for (label, source, select_name, declarator, expected) in LINKAGE_AND_TEMPLATE_REFUSAL_CASES {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let chosen = opening(fe, "main.cpp", select_name);
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let id = row(fe, source, declarator);
                assert_eq!(
                    respell_out_of_line_in_place(&session, id, &[chosen], acme),
                    Err(expected.clone()),
                    "c{compat} {label} out_of_line"
                );
                for form in FORMS {
                    assert_eq!(
                        respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form),
                        Err(expected.clone()),
                        "c{compat} {label} {form:?}"
                    );
                }
            });
        }
    }

    let shadow_src = "\
namespace preexisting { namespace acme {} }
using namespace preexisting;
namespace legacy::route { int f(); }
extern \"C++\" {
  int legacy::route::f() { return 17; }
}
";
    let sources = Sources::new("", shadow_src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let chosen = opening(fe, "main.cpp", "legacy");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, shadow_src, "legacy::route::f");
            assert_eq!(
                respell_namespace_declarator_in_place(&session, id, &[chosen], acme, Unrooted),
                Err(RequalReason::QualifierUnstable),
                "c{compat} unrooted shadow"
            );
            for form in [ParenthesizedRooted, TrailingReturn] {
                let fix =
                    respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form)
                        .unwrap_or_else(|r| panic!("c{compat} shadow {form:?}: {r:?}"));
                let edited = apply_namespace_edit(fe, shadow_src, &[chosen], "acme", form, fix);
                clang(
                    &sources,
                    compat,
                    &format!("{edited}\nint main() {{ return ::acme::route::f() != 17; }}"),
                    None,
                );
            }
        });
    }
}

/// `[class.friend]`, `[namespace.memdef]/2-3`: a function also declared as an
/// unqualified non-member `friend` inside a class in a selected opening
/// certifies in-place across all declaration orders, nested classes, class
/// templates, friend-defined sibling overloads, and combined `extern "C++"`
/// blocks. Every certified spelling compiles and runs identically under both
/// clang 19 and clang 22, preserving friendship access.
#[test]
fn in_place_friend_declared_functions_certify_and_preserve_friendship() {
    for &(label, source, check_expr) in CERTIFIED_FRIEND_CASES {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let route = ast.symbols().intern("route");
                let openings = legacy_openings(fe);
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let id = row(fe, source, "legacy::route::f");
                assert_eq!(
                    respell_out_of_line_in_place(&session, id, &openings, acme),
                    Ok(vec![acme, route]),
                    "c{compat} {label} bare rooted"
                );
                for form in FORMS {
                    let fix =
                        respell_namespace_declarator_in_place(&session, id, &openings, acme, form)
                            .unwrap_or_else(|r| panic!("c{compat} {label} {form:?}: {r:?}"));
                    assert_eq!(fix.declarator.namespace_prefix, [acme, route]);
                    let edited = apply_namespace_edit(fe, source, &openings, "acme", form, fix);
                    let program = format!("{edited}\nint main() {{ return !({check_expr}); }}");
                    clang(&sources, compat, &program, None);
                }
            });
        }
    }
}

/// `[class.friend]`, `[namespace.memdef]/2-3`: an overloaded operator also
/// declared as an unqualified friend in a moved class certifies for
/// `respell_out_of_line_in_place` and `Unrooted`.
#[test]
fn in_place_friend_operator_certifies_and_runs() {
    let source = "\
namespace legacy::route {
  class Number {
    int n;
  public:
    Number(int v) : n(v) {}
    int get() const { return n; }
    friend Number &operator+=(Number &, long);
  };
  Number &operator+=(Number &, long);
}
legacy::route::Number &legacy::route::operator+=(legacy::route::Number &a, long b) {
  a.n += int(b);
  return a;
}
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let route = ast.symbols().intern("route");
            let chosen = opening(fe, "main.cpp", "legacy");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, source, "legacy::route::operator+=");
            assert_eq!(
                respell_out_of_line_in_place(&session, id, &[chosen], acme),
                Ok(vec![acme, route]),
                "c{compat} bare rooted operator"
            );
            let fix =
                respell_namespace_declarator_in_place(&session, id, &[chosen], acme, Unrooted)
                    .unwrap_or_else(|r| panic!("c{compat} unrooted operator: {r:?}"));
            assert_eq!(fix.declarator.namespace_prefix, [acme, route]);
            let edited = apply_namespace_edit(fe, source, &[chosen], "acme", Unrooted, fix)
                .replace("legacy::route::Number", "acme::route::Number");
            let program = format!(
                "{edited}\nint main() {{\n\
                 acme::route::Number x(10);\n\
                 x += 7L;\n\
                 return x.get() != 17;\n\
                 }}"
            );
            clang(&sources, compat, &program, None);
        });
    }
}

/// `[class.friend]`, `[namespace.memdef]/2-3`: every unsound friend shape
/// refuses in-place certification with an exact reason, and clang confirms the
/// corresponding rewrite breaks compilation when friendship splits.
#[test]
fn in_place_friend_refuses_every_unsound_shape() {
    for (label, source, select_idx, expected) in UNSOUND_FRIEND_CASES {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let chosen = legacy_openings(fe)[*select_idx];
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let id = row(fe, source, "legacy::route::f");
                assert_eq!(
                    respell_out_of_line_in_place(&session, id, &[chosen], acme),
                    Err(expected.clone()),
                    "c{compat} {label} out_of_line"
                );
                for form in FORMS {
                    assert_eq!(
                        respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form),
                        Err(expected.clone()),
                        "c{compat} {label} {form:?}"
                    );
                }
            });
        }
    }

    // Oracle check: applying the refused retained-friend edit breaks friendship
    // access under both clang 19 and clang 22.
    let broken_retained = RETAINED_FRIEND_SRC
        .replacen("namespace legacy::route", "namespace acme::route", 1)
        .replace("int legacy::route::f()", "int ::acme::route::f()")
        .replace("RetainedBox{}.secret", "legacy::route::RetainedBox{}.secret");
    let oracle_sources = Sources::new("", RETAINED_FRIEND_SRC);
    for compat in ["19", "22"] {
        clang(
            &oracle_sources,
            compat,
            &format!("{broken_retained}\nint main() {{ return acme::route::f() != 7; }}"),
            Some("private member"),
        );
    }
}

/// `[namespace.memdef]/3`: a hidden-friend-only function (with no prior
/// ordinary namespace-scope declaration) and direct queries on a `friend`
/// declaration's own row remain refused in-place.
#[test]
fn in_place_hidden_friend_only_and_friend_row_refuse() {
    let hidden_only = "\
namespace legacy::route {
  class Box {
    int secret = 7;
    friend int f(Box);
  };
}
int legacy::route::f(legacy::route::Box b) { return b.secret; }
";
    let hidden_sources = Sources::new("", hidden_only);
    for compat in ["19", "22"] {
        hidden_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let chosen = opening(fe, "main.cpp", "legacy");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, hidden_only, "legacy::route::f");
            assert!(
                matches!(
                    respell_out_of_line_in_place(&session, id, &[chosen], acme),
                    Err(RequalReason::NoEvidence | RequalReason::QualifierUnstable)
                ),
                "c{compat} hidden-only out_of_line must refuse"
            );
            for form in FORMS {
                assert!(
                    matches!(
                        respell_namespace_declarator_in_place(&session, id, &[chosen], acme, form),
                        Err(RequalReason::NoEvidence | RequalReason::QualifierUnstable)
                    ),
                    "c{compat} hidden-only {form:?} must refuse"
                );
            }
        });
    }

    let friend_row_src = "\
namespace legacy::route { int f(); }
struct Outsider { friend int legacy::route::f(); };
int legacy::route::f() { return 7; }
";
    let friend_sources = Sources::new("", friend_row_src);
    for compat in ["19", "22"] {
        friend_sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let chosen = opening(fe, "main.cpp", "legacy");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let offset = friend_row_src.find("friend int legacy::route::f").unwrap()
                + "friend int legacy::route::".len();
            let at = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
            let friend_id = ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.range.lo == at && r.role == RefRole::Elaborated).then_some(id)
                })
                .unwrap();
            assert_eq!(
                respell_out_of_line_in_place(&session, friend_id, &[chosen], acme),
                Err(RequalReason::DeclarativeRow)
            );
            for form in FORMS {
                assert_eq!(
                    respell_namespace_declarator_in_place(
                        &session,
                        friend_id,
                        &[chosen],
                        acme,
                        form,
                    ),
                    Err(RequalReason::DeclarativeRow)
                );
            }
        });
    }
}
