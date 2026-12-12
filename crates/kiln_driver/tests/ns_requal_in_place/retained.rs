//! Declarator admission on the retained side of an opening split.

use kiln_driver::{
    AddedUsingDirective, MemberDeclaratorForm, requal_admissible, respell_admissible,
    respell_member_declarator_admissible,
};

use super::member::clang;
use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

fn loc(fe: &FrontEnd<'_, '_>, source: &str, text: &str) -> kiln_source::Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.find(text).unwrap()).unwrap())
}

fn retained_session<'a>(
    fe: &FrontEnd<'a, '_>,
    opening: DeclId,
    added: &[AddedUsingDirective<'_>],
) -> Result<RequalSession<'a, 'static>, RequalReason> {
    RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        fe.ast.symbols().intern("mason"),
        added,
    )
}

fn redecl_at(fe: &FrontEnd<'_, '_>, file: &str, source: &str, name: &str) -> WrittenRefId {
    let offset = u32::try_from(source.rfind(name).unwrap()).unwrap();
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| {
            let (fid, at) = fe.sm.offset_of(row.range.lo)?;
            (row.role == RefRole::Redecl
                && at == offset
                && Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == file))
            .then_some(id)
        })
        .unwrap_or_else(|| panic!("missing redeclaration of {name} in {file}"))
}

#[test]
fn retained_namespace_and_class_declarators_observe_the_opening_partition() {
    const DECLS: &str = "namespace legacy::route {
      struct Local { int n; };
      template<class T> struct Box { int n; };
      void touch(Local);
      Box<Local> make();
      struct Adapter { void anchor(); Adapter(Local, int); int n; };
    }";
    const MOVED: &str = "namespace legacy::route { constexpr int moving_only = -7; }";
    let definitions = "using namespace legacy;
      void route::touch(Local) {}
      Box<Local> route::make() { return {37}; }
      void route::Adapter::anchor() { n += 1; }
      route::Adapter::Adapter(Local p, int q) : n(p.n + q) {}";
    // Box and Local are needed both before and inside the declarator-id.
    let using = "using legacy::route::Box; using legacy::route::Local;";
    for select_first in [true, false] {
        let declarations =
            if select_first { format!("{MOVED}\n{DECLS}") } else { format!("{DECLS}\n{MOVED}") };
        let source = format!("{declarations}\n{using}\n{definitions}\n");
        let sources = Sources::new("", &source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let intern = |text| ast.symbols().intern(text);
                let mason = intern("mason");
                let legacy = intern("legacy");
                let route = intern("route");
                let selected = ast.namespace_defs().filter(|n| {
                    ast.decls.get(n.decl).name().as_ident() == Some(legacy)
                }).nth(usize::from(!select_first)).unwrap();
                let retained = ast.namespace_defs().find(|n| {
                    n.decl != selected.decl && ast.decls.get(n.decl).name().as_ident() == Some(legacy)
                }).unwrap();
                let target = NsRef::Real(ast.primary_context(retained.decl));
                let added = AddedUsingDirective {
                    at: loc(fe, &source, "void route::touch"),
                    written: &[mason], rooted: true, target: &[mason], guard: false, at_boundary: None,
                };
                let session = retained_session(fe, selected.decl, &[added]).unwrap();
                let not_yet = retained_session(fe, selected.decl, &[AddedUsingDirective {
                    at: loc(fe, &source, "Box<Local> route::make"), ..added
                }]).unwrap();
                let touch = row(fe, &source, "route::touch");
                assert_eq!(respell_admissible(&not_yet, touch, 0, tu, false), Ok(vec![]));
                assert_eq!(respell_admissible(&session, touch, 0, tu, false), Err(R::QualifierUnstable));
                assert_eq!(respell_admissible(&session, touch, 0, target, true), Ok(vec![legacy]));
                let make = row(fe, &source, "route::make");
                assert_eq!(respell_admissible(&session, make, 0, target, true), Err(R::QualifierGlues));
                assert_eq!(respell_admissible(&session, make, 0, target, false), Ok(vec![legacy]));

                let anchor = row(fe, &source, "route::Adapter::anchor");
                assert_eq!(respell_member_declarator_admissible(&session, anchor, 0, tu, Unrooted), Err(R::QualifierUnstable));
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    let edit = respell_member_declarator_admissible(&session, anchor, 0, target, form)
                        .unwrap_or_else(|reason| panic!("c{compat}, {form:?}: {reason:?}"));
                    assert_eq!(edit.namespace_prefix, [legacy]);
                }
                let ctor = row(fe, &source, "route::Adapter::Adapter");
                assert_eq!(respell_member_declarator_admissible(&session, ctor, 0, tu, Unrooted), Err(R::QualifierUnstable));
                let edit = respell_member_declarator_admissible(&session, ctor, 0, target, Unrooted).unwrap();
                assert_eq!(edit.namespace_prefix, [legacy]);

                let selected_name = selected.name.unwrap();
                let lo = fe.sm.offset_of(selected_name.lo).unwrap().1 as usize;
                let hi = fe.sm.offset_of(selected_name.hi).unwrap().1 as usize;
                assert_eq!(&source[lo..hi], "legacy");
                let mut applied = source.clone();
                applied.replace_range(lo..hi, mason.as_str(ast.symbols()));
                let applied = applied
                    .replace("void route::touch", "using namespace ::mason;\nvoid ::legacy::route::touch")
                    .replace("Box<Local> route::make", "Box<Local> legacy::route::make")
                    .replace("void route::Adapter::anchor", "void (::legacy::route::Adapter::anchor)")
                    .replace("route::Adapter::Adapter", "legacy::route::Adapter::Adapter");
                let program = format!("{applied}\nnamespace mason::{route} {{struct Adapter {{ int n; }};}}\nint main() {{
                  legacy::route::Adapter a({{4}}, 6); a.anchor();
                  return !(a.n == 11 && legacy::route::make().n == 37 && mason::route::moving_only == -7);
                }}", route = route.as_str(ast.symbols()));
                clang(&sources, compat, &program, None);
                clang(&sources, compat, &program.replace("void ::legacy::route::touch", "void route::touch"), Some("ambiguous"));
            });
        }
    }
}

#[test]
fn directive_order_chain_and_qualified_transitive_lookup() {
    let source = "namespace legacy::route { int helper() { return 13; } }
      namespace legacy::route { int shifted() { return 23; } }
      namespace feed { namespace tap { using namespace ::legacy::route; } }
      using namespace feed;
      using namespace ::legacy::route;
      int a() { return legacy::route::helper(); }
      int b() { return tap::helper(); }
      int c() { return tap::helper(); }
      int d() { return shifted(); }
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let intern = |s| ast.symbols().intern(s);
            let mason = intern("mason");
            let legacy = intern("legacy");
            let route = intern("route");
            let selected = ast.namespace_defs().filter(|n| {
                ast.decls.get(n.decl).name().as_ident() == Some(legacy)
            }).nth(1).unwrap();
            let at = loc(fe, source, "int c()");
            let root = AddedUsingDirective { at, written: &[mason], rooted: true, target: &[mason], guard: false, at_boundary: None };
            let short = AddedUsingDirective { at, written: &[route], rooted: false, target: &[mason, route], guard: false, at_boundary: None };
            for additions in [&[short][..], &[short, root]] {
                let session = retained_session(fe, selected.decl, additions).unwrap();
                assert_eq!(session.added_directive_nomination(0), Err(R::DirectiveNomination));
            }
            let session = retained_session(fe, selected.decl, &[root, short]).unwrap();
            assert!(session.added_directive_nomination(0).is_ok());
            assert!(session.added_directive_nomination(1).is_ok());
            let feed = intern("feed");
            let tap = intern("tap");
            let inside = AddedUsingDirective {
                at: loc(fe, source, "using namespace ::legacy::route"),
                written: &[mason, route], rooted: true, target: &[mason, route], guard: false, at_boundary: None,
            };
            let session = retained_session(fe, selected.decl, &[root, short, inside]).unwrap();
            let expr = ast.written_refs.iter().find_map(|(id, row)| {
                (row.role == RefRole::Expr && row.range.lo == loc(fe, source, "shifted(); }")).then_some(id)
            }).unwrap();
            let target = NsRef::Real(opening(fe, "main.cpp", "tap"));
            // The projected candidate imported into tap is visible through a
            // qualified name even though its declaration originally belonged to legacy.
            let no_inside = retained_session(fe, selected.decl, &[root, short]).unwrap();
            assert_eq!(requal_admissible(&no_inside, expr, target, true), Err(R::QualifierUnstable));
            assert_eq!(requal_admissible(&session, expr, target, true), Ok(vec![feed, tap]));
            let projected_source = source.replacen("namespace legacy::route { int shifted", "namespace mason::route { int shifted", 1)
                .replacen("using namespace ::legacy::route;", "using namespace ::mason::route; using namespace ::legacy::route;", 1)
                .replace("int c()", "using namespace ::mason; using namespace route;\nint c()")
                .replace("return shifted();", "return ::feed::tap::shifted();");
            clang(&sources, compat, &format!("{projected_source}\nint main() {{ return !(a() == 13 && c() == 13 && d() == 23); }}"), None);
        });
    }
}

#[test]
fn projected_directive_site_and_nomination_require_exact_evidence() {
    let source = "namespace legacy { namespace route {} }
      namespace legacy { inline namespace vers { namespace route {} }
        int position;
      }
      extern \"C++\" { int linked; }
      int f() { return 17; }
      #define DEF(name) int name;
      DEF(macro_decl)
      using namespace legacy;
      int end;
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let intern = |s| ast.symbols().intern(s);
            let legacy = intern("legacy");
            let mason = intern("mason");
            let vers = intern("vers");
            let route = intern("route");
            let selected = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .nth(1)
                .unwrap();
            let directive = |position, written, rooted, target| AddedUsingDirective {
                at: loc(fe, source, position),
                written,
                rooted,
                target,
                guard: false,
                at_boundary: None,
            };
            let moved = [mason];
            let short = [route];
            let moved_route = [mason, vers, route];
            let kept_route = [legacy, route];
            for at in ["int linked", "return 17", "macro_decl)"] {
                assert_eq!(
                    retained_session(fe, selected.decl, &[directive(at, &moved, true, &moved)])
                        .unwrap_err(),
                    R::DirectiveSite
                );
            }
            assert_eq!(
                retained_session(
                    fe,
                    selected.decl,
                    &[directive("namespace legacy", &moved, true, &moved)]
                )
                .unwrap()
                .added_directive_nomination(0),
                Err(R::DirectiveNomination)
            );
            // Unqualified lookup starts within the renamed opening and
            // sees the namespace contributed by its inline namespace.
            retained_session(
                fe,
                selected.decl,
                &[directive("int position", &short, false, &moved_route)],
            )
            .unwrap()
            .added_directive_nomination(0)
            .unwrap();
            assert_eq!(
                retained_session(
                    fe,
                    selected.decl,
                    &[directive("int position", &short, false, &kept_route)]
                )
                .unwrap()
                .added_directive_nomination(0),
                Err(R::DirectiveNomination)
            );
            let expose = directive("int end", &moved, true, &moved);
            let ambiguous = directive("int end", &short, false, &moved_route);
            assert_eq!(
                retained_session(fe, selected.decl, &[expose, ambiguous])
                    .unwrap()
                    .added_directive_nomination(1),
                Err(R::DirectiveNomination)
            );
            let edited = source
                .replacen("namespace legacy { inline", "namespace mason { inline", 1)
                .replace("int position;", "using namespace route; int position;")
                .replace("int end;", "using namespace ::mason;\nint main() { return f() != 17; }");
            clang(&sources, compat, &edited, None);
            clang(
                &sources,
                compat,
                &edited.replace("int main()", "using namespace route; int main()"),
                Some("ambiguous"),
            );
        });
    }
}

#[test]
fn retained_header_and_source_declarators_with_leading_types_and_complex_parameters() {
    let header = "inline void route::header_void() { ++seen; }
      inline void route::header_word(Word n) { seen += n; }
    ";
    let source = "namespace legacy::route {
        using Word = int;
        struct Local { int n; };
        namespace more { struct Item { int n; }; }
        template<class T> struct Box { int n; };
        inline int seen;
        void header_void(); void header_word(Word);
        Box<Local> unqualified();
        Box<Local> qualified();
        Box<Local> multiline(Local, const more::Item&, Word);
        void params(Local, const more::Item&, Word (*)(Word));
        Local nominal();
      }
      namespace legacy::route { constexpr int moved_only = 1; }
      using namespace legacy;
      using legacy::route::Local; using legacy::route::Box;
      #include \"lookup.h\"
      Box<Local> route::unqualified() { return {11}; }
      legacy::route::Box<Local> route::qualified() { return {15}; }
      legacy::route::Box<Local>
        route::multiline(Local a, const more::Item& b, Word c) { return {a.n + b.n + c}; }
      void route::params(Local a, const more::Item& b, Word (*op)(Word)) { seen += op(a.n + b.n); }
      Local route::nominal() { return {27}; }
      int twice(int n) { return n * 2; }
    ";
    for compat in ["19", "22"] {
        let sources = Sources::new(header, source);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let mason = ast.symbols().intern("mason");
            let roots = ast.namespace_defs().filter(|n| {
                ast.decls.get(n.decl).name().as_ident() == Some(legacy)
            }).collect::<Vec<_>>();
            let old = NsRef::Real(ast.primary_context(roots[0].decl));
            let tu = NsRef::Real(ast.tu);
            let session = retained_session(fe, roots[1].decl, &[AddedUsingDirective {
                at: loc(fe, source, "using namespace legacy;"), written: &[mason], rooted: true, target: &[mason], guard: false, at_boundary: None,
            }]).unwrap();
            let mut edited_header = header.to_owned();
            let mut edited = source
                .replace("namespace legacy::route { constexpr", "namespace mason::route { constexpr")
                .replace("using namespace legacy;", "using namespace ::mason;\nusing namespace legacy;")
                .replace("\"lookup.h\"", "\"edited.h\"");
            for (file, input, name, glues) in [
                ("lookup.h", header, "header_void", false),
                ("lookup.h", header, "header_word", false),
                ("main.cpp", source, "unqualified", true),
                ("main.cpp", source, "qualified", true),
                ("main.cpp", source, "multiline", true),
                ("main.cpp", source, "params", false),
                ("main.cpp", source, "nominal", true),
            ] {
                let terminal = redecl_at(fe, file, input, name);
                assert_eq!(respell_admissible(&session, terminal, 0, tu, false), Err(R::QualifierUnstable), "{compat}: {name}");
                let direct = respell_admissible(&session, terminal, 0, old, true);
                let answer = if glues {
                    assert_eq!(direct, Err(R::QualifierGlues), "{compat}: {name}");
                    respell_admissible(&session, terminal, 0, old, false)
                } else {
                    direct
                }.unwrap_or_else(|why| panic!("{compat}: {name}: {why:?}"));
                assert_eq!(answer, [legacy]);
                let path = answer.iter().map(|s| s.as_str(ast.symbols())).collect::<Vec<_>>().join("::");
                let out = if file == "lookup.h" { &mut edited_header } else { &mut edited };
                *out = out.replace(&format!("route::{name}"), &format!("{}{path}::route::{name}", if glues { "" } else { "::" }));
            }
            std::fs::write(sources.0.join("edited.h"), edited_header).unwrap();
            let program = format!("{edited}\nint main() {{
              namespace route = legacy::route;
              route::header_void(); route::header_word(2); route::params({{3}}, {{4}}, twice);
              return !(route::seen == 17 && route::unqualified().n == 11 && route::qualified().n == 15
                && route::multiline({{4}}, {{5}}, 9).n == 18 && route::nominal().n == 27 && mason::route::moved_only);
            }}");
            clang(&sources, compat, &program, None);
        });
    }
}

#[test]
fn retaining_a_definition_cannot_supply_a_missing_or_split_owner() {
    let source = "namespace legacy::route { int split(); int retained(); }
      namespace legacy::route { int split(); int moved(); struct X { void f(); }; }
      int legacy::route::split() { return 5; }
      int legacy::route::moved() { return 7; }
      void legacy::route::X::f() {}
      namespace legacy { int route::retained() { return 11; } }
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let roots = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .collect::<Vec<_>>();
            let tu = NsRef::Real(ast.tu);
            let session = retained_session(fe, roots[1].decl, &[]).unwrap();
            for name in ["legacy::route::split", "legacy::route::moved"] {
                assert_eq!(
                    respell_admissible(&session, row(fe, source, name), 0, tu, false),
                    Err(R::QualifierUnstable),
                    "{compat}: {name}"
                );
            }
            assert!(
                respell_member_declarator_admissible(
                    &session,
                    row(fe, source, "legacy::route::X::f"),
                    0,
                    tu,
                    Unrooted
                )
                .is_err()
            );
            let retained = row(fe, source, "route::retained");
            assert_eq!(respell_admissible(&session, retained, 0, tu, false), Ok(vec![]));
            let wrong_enclosure = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[roots[1].decl, roots[2].decl],
                ast.symbols().intern("mason"),
                &[],
            )
            .unwrap();
            assert_eq!(
                respell_admissible(&wrong_enclosure, retained, 0, NsRef::Real(roots[0].decl), true),
                Err(R::QualifierUnstable)
            );
        });
    }
}

#[test]
fn retained_namespace_forms_reenter_the_projected_owner() {
    use kiln_driver::respell_namespace_declarator_admissible;

    let source = "template<class> struct Box {int n;}; struct Local {};
      namespace legacy::route { Box<Local> make(); }
      namespace legacy { namespace route {} namespace tools { struct Local {}; } }
      namespace legacy::route { int anchor; }
      using namespace legacy;
      Box<Local> route::make() { return {37}; }
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let intern = |text| ast.symbols().intern(text);
            let legacy = intern("legacy");
            let mason = intern("mason");
            let tools = intern("tools");
            let roots = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .collect::<Vec<_>>();
            let target = NsRef::Real(roots[0].decl);
            let added = AddedUsingDirective {
                at: loc(fe, source, "using namespace legacy;"),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let conflict = AddedUsingDirective {
                at: loc(fe, source, "int anchor"),
                written: &[mason, tools],
                rooted: true,
                target: &[mason, tools],
                guard: false,
                at_boundary: None,
            };
            let session = retained_session(fe, roots[1].decl, &[added]).unwrap();
            let shadow_session = retained_session(fe, roots[1].decl, &[added, conflict]).unwrap();
            let terminal = row(fe, source, "route::make");
            let check = |session, form| {
                respell_namespace_declarator_admissible(session, terminal, 0, target, form)
            };
            assert_eq!(check(&shadow_session, TrailingReturn), Err(R::TrailingReturnLookup));
            assert_eq!(
                check(&shadow_session, ParenthesizedRooted).unwrap().namespace_prefix,
                [legacy]
            );
            for (form, output) in [
                (Unrooted, "Box<Local> legacy::route::make()"),
                (ParenthesizedRooted, "Box<Local> (::legacy::route::make)()"),
                (TrailingReturn, "auto ::legacy::route::make() -> Box<Local>"),
            ] {
                let edit =
                    check(&session, form).unwrap_or_else(|r| panic!("c{compat}, {form:?}: {r:?}"));
                assert_eq!(edit.namespace_prefix, [legacy]);
                assert_eq!(edit.trailing_return.is_some(), form == TrailingReturn);
                let byte = |loc| fe.sm.offset_of(loc).unwrap().1 as usize;
                let range = |span: kiln_source::Span| byte(span.lo)..byte(span.hi);
                let id = range(edit.declarator_id);
                let path = edit
                    .namespace_prefix
                    .iter()
                    .map(|s| s.as_str(ast.symbols()))
                    .collect::<Vec<_>>()
                    .join("::");
                let declarator = match form {
                    Unrooted => format!("{path}::{}", &source[id.clone()]),
                    ParenthesizedRooted => format!("(::{path}::{})", &source[id.clone()]),
                    TrailingReturn => format!("::{path}::{}", &source[id.clone()]),
                };
                let mut applied = source.to_owned();
                if let Some((ty, at)) = edit.trailing_return {
                    applied.insert_str(byte(at), &format!(" -> {}", &source[range(ty)]));
                }
                applied.replace_range(id, &declarator);
                if let Some((ty, _)) = edit.trailing_return {
                    applied.replace_range(range(ty), "auto");
                }
                assert!(applied.contains(output), "{applied}");
                let program = applied.replace("namespace legacy {", "namespace mason {").replace(
                    "using namespace legacy;",
                    "using namespace ::mason; using namespace legacy;",
                );
                let program =
                    format!("{program}\nint main() {{ return ::legacy::route::make().n != 37; }}");
                clang(&sources, compat, &program, None);
                if form == TrailingReturn {
                    let ambiguous = program
                        .replace("int anchor;", "using namespace ::mason::tools; int anchor;");
                    clang(&sources, compat, &ambiguous, Some("ambiguous"));
                }
            }
        });
    }
}

#[test]
fn unnamed_namespace_renamed_side_carries_its_own_implicit_directive() {
    // Renaming the second unnamed opening gives the renamed side its own
    // implicit using-directive, making `sys::g` ambiguous after `using namespace ::mason;`.
    for (label, source, renamed_needle, renamed_to) in [
        (
            "single",
            "struct T { int n; };
      namespace legacy { namespace { int pad; } }
      namespace legacy { namespace { namespace sys { int z; } } }
      namespace sys { T g(); }
      T sys::g() { return {1}; }
    ",
            "namespace legacy { namespace { namespace sys",
            "namespace mason { namespace { namespace sys",
        ),
        (
            "nested",
            "struct T { int n; };
      namespace legacy { namespace { namespace { int pad; } } }
      namespace legacy { namespace { namespace { namespace sys { int z; } } } }
      namespace sys { T g(); }
      T sys::g() { return {1}; }
    ",
            "namespace legacy { namespace { namespace { namespace sys",
            "namespace mason { namespace { namespace { namespace sys",
        ),
    ] {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let legacy = ast.symbols().intern("legacy");
                let mason = ast.symbols().intern("mason");
                let tu = NsRef::Real(ast.tu);
                let roots = ast
                    .namespace_defs()
                    .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                    .collect::<Vec<_>>();
                let added = AddedUsingDirective {
                    at: loc(fe, source, "T sys::g"),
                    written: &[mason],
                    rooted: true,
                    target: &[mason],
                    guard: false,
                    at_boundary: None,
                };
                let session = retained_session(fe, roots[1].decl, &[added]).unwrap();
                let g = row(fe, source, "sys::g");
                assert_eq!(
                    respell_admissible(&session, g, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "{compat}: {label}"
                );
                let applied = source
                    .replacen(renamed_needle, renamed_to, 1)
                    .replace("T sys::g()", "using namespace ::mason;\nT sys::g()");
                clang(
                    &sources,
                    compat,
                    &format!("{applied}\nint main() {{ return ::sys::g().n - 1; }}"),
                    Some("reference to 'sys' is ambiguous"),
                );
            });
        }
    }
}

#[test]
fn unnamed_namespace_renamed_side_propagates_through_qualified_lookup() {
    let source = "namespace legacy { namespace { int pad; } namespace sys { int g(); } }
      namespace legacy { namespace { namespace sys { int z; } } }
      namespace feed { using namespace ::legacy; }
      namespace feed { int anchor; }
      int feed::sys::g() { return 1; }
      int main() { return legacy::sys::g() - 1; }
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let mason = ast.symbols().intern("mason");
            let tu = NsRef::Real(ast.tu);
            let roots = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .collect::<Vec<_>>();
            let added = AddedUsingDirective {
                at: loc(fe, source, "int anchor;"),
                written: &[mason],
                rooted: true,
                target: &[mason],
                guard: false,
                at_boundary: None,
            };
            let session = retained_session(fe, roots[1].decl, &[added]).unwrap();
            let g = row(fe, source, "feed::sys::g");
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, g, 0, tu, rooted),
                    Err(R::QualifierUnstable),
                    "{compat}: rooted={rooted}"
                );
            }
            let applied = source
                .replacen(
                    "namespace legacy { namespace { namespace sys",
                    "namespace mason { namespace { namespace sys",
                    1,
                )
                .replace("int anchor;", "using namespace ::mason; int anchor;");
            clang(&sources, compat, &applied, Some("ambiguous"));
            clang(
                &sources,
                compat,
                &applied.replace("int feed::sys::g()", "int ::feed::sys::g()"),
                Some("ambiguous"),
            );
        });
    }
}

#[test]
fn unnamed_namespace_retained_side_keeps_its_own_implicit_directive() {
    // Renaming the first unnamed opening must keep the retained side's own
    // implicit using-directive for its retained unnamed opening.
    let source = "namespace legacy { namespace { int moved_pad; } }
      namespace legacy { namespace { struct Impl { void run(); int n = 0; }; } }
      namespace legacy { void Impl::run() { n = 1; } }
      namespace legacy { int check() { Impl i; i.run(); return i.n - 1; } }
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let tu = NsRef::Real(ast.tu);
            let roots = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .collect::<Vec<_>>();
            let session = retained_session(fe, roots[0].decl, &[]).unwrap();
            let run = row(fe, source, "Impl::run");
            assert_eq!(respell_admissible(&session, run, 0, tu, false), Ok(vec![]), "{compat}");
            let edit = respell_member_declarator_admissible(&session, run, 0, tu, Unrooted)
                .unwrap_or_else(|why| panic!("{compat}: {why:?}"));
            assert!(edit.namespace_prefix.is_empty());
            let applied = source.replacen(
                "namespace legacy { namespace { int moved_pad;",
                "namespace mason { namespace { int moved_pad;",
                1,
            );
            clang(
                &sources,
                compat,
                &format!("{applied}\nint main() {{ return legacy::check(); }}"),
                None,
            );
        });
    }
}

#[test]
fn inline_namespace_template_redeclaration_requires_direct_owner_in_split() {
    let source = "namespace legacy { inline namespace v1 { inline namespace v2 { template<class T> int f(T); } } }
      namespace legacy { template<class T> int v1::f(T); }
      namespace legacy { int moved; }
      template<class T> int legacy::v1::v2::f(T) { return 0; }
      int main() { return legacy::f(1); }
    ";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let tu = NsRef::Real(ast.tu);
            let roots = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .collect::<Vec<_>>();
            let redecl = row(fe, source, "v1::f");
            let plain =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                respell_admissible(&plain, redecl, 0, tu, false),
                Err(R::GccPortability),
                "{compat}: plain session"
            );
            let split = retained_session(fe, roots[2].decl, &[]).unwrap();
            assert_eq!(
                respell_admissible(&split, redecl, 0, tu, false),
                Err(R::GccPortability),
                "{compat}: split session"
            );
        });
    }
}
