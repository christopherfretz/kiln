//! The first declaration of a staying member of a namespace in one unit
//! ([namespace.udir], [basic.scope.namespace], [namespace.memdef]).

use std::path::Path;
use std::process::Command;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, FrontEndReport, run_front_end};
use kiln_driver::{
    FirstStayDeclaration, NamespaceRename, StayDeclaration, StayNominee, StaySet, StayUnknown,
    decl_identity_key,
};

use super::scratch;

/// Every staying member that the units below may declare, all in one unit
/// so that each has an identity key (a refactoring client's plan keys
/// them the same way, from another parse).
const PLAN: &str = "
namespace other { struct thing {}; }
namespace legacy {
  struct Moved {};
  int moved_fn();
  namespace sys { int now(); }
  inline namespace v1 { int versioned(); }
  int s0(); int s1(); int s2(); int s3(); int s4(); int s5();
  int s6(); int s7(); int s8(); int s9(); int s10(); int s11();
  struct X;
  void hidden(X);
  int by_macro();
  extern \"C\" int c_stay();
  template<class T> struct Tmpl {};
  template<> struct Tmpl<int> {};
  template<class T> struct Tmpl<T*> {};
  template struct Tmpl<long>;
  using other::thing;
  extern int blockstay;
  int a_first();
  int b_second();
  int header_stay();
  int twice_stay();
  struct Kept { int member(); };
}
";

/// The keys of the plan's members, by the phrase and name that declare them.
struct Plan(Vec<(String, Box<[u8]>)>);

impl Plan {
    fn key(&self, name: &str) -> Box<[u8]> {
        self.0.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name}")).1.clone()
    }

    fn keys(&self, names: &[&str]) -> Vec<Box<[u8]>> {
        names.iter().map(|n| self.key(n)).collect()
    }
}

const PLANNED: &[(&str, &str, &str)] = &[
    ("moved_fn", "int moved_fn", "moved_fn"),
    ("Moved", "struct Moved", "Moved"),
    ("sys", "namespace sys", "sys"),
    ("now", "int now", "now"),
    ("versioned", "int versioned", "versioned"),
    ("s0", "int s0", "s0"),
    ("s1", "int s1", "s1"),
    ("s2", "int s2", "s2"),
    ("s3", "int s3", "s3"),
    ("s4", "int s4", "s4"),
    ("s5", "int s5", "s5"),
    ("s6", "int s6", "s6"),
    ("s7", "int s7", "s7"),
    ("s8", "int s8", "s8"),
    ("s9", "int s9", "s9"),
    ("s10", "int s10", "s10"),
    ("s11", "int s11", "s11"),
    ("hidden", "void hidden", "hidden"),
    ("by_macro", "int by_macro", "by_macro"),
    ("c_stay", "int c_stay", "c_stay"),
    ("Tmpl<int>", "struct Tmpl<int>", "Tmpl"),
    ("Tmpl<T*>", "struct Tmpl<T*>", "Tmpl"),
    ("Tmpl<long>", "struct Tmpl<long>", "Tmpl"),
    ("using thing", "using other::thing", "thing"),
    ("blockstay", "int blockstay", "blockstay"),
    ("a_first", "int a_first", "a_first"),
    ("b_second", "int b_second", "b_second"),
    ("header_stay", "int header_stay", "header_stay"),
    ("twice_stay", "int twice_stay", "twice_stay"),
    ("member", "int member", "member"),
    ("legacy", "namespace legacy", "legacy"),
];

fn options(dir: &Path, record: bool) -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = record;
    opts
}

fn run<R: Send>(
    dir: &Path,
    compat: u8,
    extra: &[&str],
    record: bool,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> FrontEndReport<R> {
    run_with(dir, compat, extra, options(dir, record), f)
}

fn run_with<R: Send>(
    dir: &Path,
    compat: u8,
    extra: &[&str],
    opts: FrontEndOptions,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> FrontEndReport<R> {
    let mut args = vec!["-std=c++20".to_owned(), format!("-fclang-compat={compat}")];
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    args.extend(["-fsyntax-only".to_owned(), "main.cpp".to_owned()]);
    run_front_end("kiln++", &args, opts, f).unwrap()
}

/// Parses `main` (in `dir`, with `files` beside it) and answers the query
/// for `legacy` and the plan's members `stay`.
fn answer(
    dir: &Path,
    compat: u8,
    main: &str,
    files: &[(&str, &str)],
    stay: &[Box<[u8]>],
) -> FirstStayDeclaration {
    std::fs::write(dir.join("main.cpp"), main).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let report = run(dir, compat, &[], true, |fe| {
        let set = StaySet { keys: stay, ..StaySet::default() };
        let answer = fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set);
        if let FirstStayDeclaration::Unknown(StayUnknown::Unkeyable(d)) = answer {
            let node = fe.ast.decls.get(d);
            let at = fe.sm.offset_of(fe.sm.expansion_loc(node.loc()));
            eprintln!("unkeyable {d:?}: {:?} at {at:?}", node.kind());
        }
        answer
    });
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

/// The keys of the plan, parsed once per compatibility level.
fn plan(dir: &Path, compat: u8) -> Plan {
    std::fs::write(dir.join("main.cpp"), PLAN).unwrap();
    let report = run(dir, compat, &[], false, |fe| {
        let mut keys = Vec::new();
        for &(label, phrase, name) in PLANNED {
            let d = declared(fe, PLAN, phrase, name);
            let key = decl_identity_key(fe.ast, fe.sm, d, None)
                .unwrap_or_else(|| panic!("{label} has no key"));
            keys.push((label.to_owned(), key));
        }
        Plan(keys)
    });
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

/// The declaration whose location is `name` in the first `phrase` of the
/// main file (a template's pattern stands for its template, a
/// using-declaration's shadow for it).
fn declared(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, name: &str) -> DeclId {
    let offset = u32::try_from(src.find(phrase).unwrap() + phrase.find(name).unwrap()).unwrap();
    let main = fe.main_file.unwrap();
    let ast = fe.ast;
    let at: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            fe.sm.offset_of(fe.sm.spelling_loc(ast.decls.get(d).loc())) == Some((main, offset))
        })
        .collect();
    let keyed = |d: &&DeclId| decl_identity_key(ast, fe.sm, **d, None).is_some();
    let pick = |kinds: &[DeclKind]| {
        at.iter().filter(|d| kinds.contains(&ast.decls.get(**d).kind())).find(keyed).copied()
    };
    pick(&[
        DeclKind::ClassTemplate,
        DeclKind::ClassTemplateSpecialization,
        DeclKind::ClassTemplatePartialSpecialization,
        DeclKind::Using,
    ])
    .or_else(|| at.iter().find(keyed).copied())
    .unwrap_or_else(|| panic!("no keyed declaration at {phrase:?} {name:?}: {at:?}"))
}

/// The primary namespace at `path`.
fn namespace(fe: &FrontEnd<'_, '_>, path: &[&str]) -> DeclId {
    let ast = fe.ast;
    let mut ns = ast.tu;
    for step in path {
        let name = DeclName::ident(ast.symbols().get(step).unwrap());
        ns = ast.primary_context(ast.lookup.lookup_local(ns, name).iter().next().unwrap());
    }
    ns
}

fn yes(answer: FirstStayDeclaration) -> StayDeclaration {
    let FirstStayDeclaration::Yes(first) = answer else { panic!("{answer:?}") };
    first
}

/// Checks that `first` is the declaration of `name` in the first `phrase`
/// of `file` (whose text is `text`), in the main file's instance or in the
/// instance entered by the include directive on line `line` of the main
/// file.
fn check_position(
    first: &StayDeclaration,
    (file, text): (&str, &str),
    (phrase, name): (&str, &str),
    line: Option<u32>,
) {
    let position = first.position.as_ref().unwrap_or_else(|| panic!("{first:?}"));
    let offset = u32::try_from(text.find(phrase).unwrap() + phrase.find(name).unwrap()).unwrap();
    assert!(position.file.ends_with(file), "{position:?}");
    assert_eq!(position.offset, offset, "{phrase:?} {position:?}");
    let instance = position.instance.as_ref().unwrap_or_else(|| panic!("{position:?}"));
    assert!(instance.entered && instance.file.ends_with(file), "{instance:?}");
    match line {
        None => assert!(instance.path.is_empty(), "{instance:?}"),
        Some(line) => {
            let [site] = &instance.path[..] else { panic!("{instance:?}") };
            assert!(site.file.ends_with("main.cpp"), "{site:?}");
            assert_eq!(site.line, line, "{site:?}");
        }
    }
}

/// The 1-based line of the first `phrase` in `text`.
fn line_of(text: &str, phrase: &str) -> u32 {
    let at = text.find(phrase).unwrap();
    u32::try_from(text[..at].matches('\n').count() + 1).unwrap()
}

const LIBRARY: &str = "
namespace other { struct thing {}; }
namespace legacy { struct Moved {}; int moved_fn(); }
using namespace legacy;
Moved used;
";

#[test]
fn finds_a_stayer_declared_after_the_directive_and_never_used() {
    let dir = scratch("stay-after-directive");
    // Reduced from real code: the stayer `legacy::sys` is declared after
    // the directive and no lookup goes through the directive to it, so no
    // witness names it.
    let main = format!("{LIBRARY}namespace legacy {{ namespace sys {{ int now(); }} }}\n");
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        for stay in [&["sys"][..], &["now"], &["s0", "now"]] {
            let first = yes(answer(&dir, compat, &main, &[], &plan.keys(stay)));
            let name = if stay.contains(&"sys") { "sys" } else { "now" };
            check_position(&first, ("main.cpp", &main), ("namespace sys { int now", name), None);
            assert_eq!(first.key.as_ref(), Some(&plan.key(name)));
        }
    }
}

#[test]
fn finds_a_stayer_declared_before_the_directive() {
    let dir = scratch("stay-before-directive");
    let main = format!("namespace legacy {{ int s0(); }}\n{LIBRARY}");
    let nested = format!("namespace legacy::sys {{ int now(); }}\n{LIBRARY}");
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let first = yes(answer(&dir, compat, &main, &[], &plan.keys(&["s0"])));
        check_position(&first, ("main.cpp", &main), ("int s0", "s0"), None);
        // `legacy::sys` is opened by a nested namespace definition.
        let first = yes(answer(&dir, compat, &nested, &[], &plan.keys(&["sys", "s0"])));
        check_position(&first, ("main.cpp", &nested), ("legacy::sys", "sys"), None);
    }
}

#[test]
fn finds_a_stayer_only_in_a_nested_or_inline_namespace() {
    let dir = scratch("stay-nested-inline");
    let nested = format!("{LIBRARY}namespace legacy {{ namespace sys {{ int now(); }} }}\n");
    let inline =
        format!("{LIBRARY}namespace legacy {{ inline namespace v1 {{ int versioned(); }} }}\n");
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        // Only the member is listed; its namespace is not.
        let first = yes(answer(&dir, compat, &nested, &[], &plan.keys(&["now"])));
        check_position(&first, ("main.cpp", &nested), ("int now", "now"), None);
        let first = yes(answer(&dir, compat, &inline, &[], &plan.keys(&["versioned"])));
        check_position(&first, ("main.cpp", &inline), ("int versioned", "versioned"), None);
    }
}

#[test]
fn finds_a_stayer_beyond_any_sample() {
    let dir = scratch("stay-beyond-sample");
    // Reduced from real code: twelve stayers, of which only the tenth is
    // declared in the unit.
    let main = format!("{LIBRARY}namespace legacy {{ int s9(); }}\n");
    let names: Vec<String> = (0..12).map(|i| format!("s{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let keys = plan.keys(&names);
        let first = yes(answer(&dir, compat, &main, &[], &keys));
        assert_eq!(first.key, Some(keys[9].clone()));
        check_position(&first, ("main.cpp", &main), ("int s9", "s9"), None);
        // In reverse order too.
        let reversed: Vec<_> = keys.iter().rev().cloned().collect();
        assert_eq!(yes(answer(&dir, compat, &main, &[], &reversed)), first);
    }
}

#[test]
fn answers_no_without_a_declared_stayer() {
    let dir = scratch("stay-none");
    // Moved members are present; no staying member is declared. The
    // nominee's own openings, a local declaration, a member of another
    // namespace, and a using-declaration naming a moved member do not
    // count.
    let main = format!(
        "{LIBRARY}namespace legacy {{ int moved_fn(); }}
namespace elsewhere {{ int now(); using legacy::moved_fn; }}
namespace legacy {{ }}
int legacy::moved_fn() {{ int local = 0; struct Local {{ int m; }}; return local; }}
"
    );
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let stay = plan.keys(&["now", "s0", "s1", "sys", "versioned", "hidden", "legacy"]);
        assert_eq!(answer(&dir, compat, &main, &[], &stay), FirstStayDeclaration::No);
        // An empty stay set.
        assert_eq!(answer(&dir, compat, &main, &[], &[]), FirstStayDeclaration::No);
        // The moved members themselves would be found.
        let first = yes(answer(&dir, compat, &main, &[], &plan.keys(&["moved_fn"])));
        check_position(&first, ("main.cpp", &main), ("int moved_fn", "moved_fn"), None);
        // Declarations outside the nominee, by declaration.
        let report = run(&dir, compat, &[], true, |fe| {
            let outside = [
                namespace(fe, &["elsewhere"]),
                declared(fe, &main, "int now", "now"),
                declared(fe, &main, "struct thing", "thing"),
            ];
            let set = StaySet { decls: &outside, ..StaySet::default() };
            fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set)
        });
        assert_eq!(report.value, Some(FirstStayDeclaration::No));
    }
}

#[test]
fn reports_the_first_declaration_in_unit_order() {
    let dir = scratch("stay-first");
    // The stayer is redeclared in a header before its definition, and two
    // stayers are listed in reverse order of their declarations.
    let header = "namespace legacy { int a_first(); }\n";
    let main = format!(
        "#include \"fwd.h\"
{LIBRARY}namespace legacy {{ int b_second(); }}
int legacy::a_first() {{ return 1; }}
int legacy::b_second() {{ return 2; }}
"
    );
    std::fs::write(dir.join("main.cpp"), &main).unwrap();
    std::fs::write(dir.join("fwd.h"), header).unwrap();
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let stay = plan.keys(&["b_second", "a_first"]);
        let first = yes(answer(&dir, compat, &main, &[], &stay));
        check_position(&first, ("fwd.h", header), ("int a_first", "a_first"), Some(1));
        let only_b = yes(answer(&dir, compat, &main, &[], &plan.keys(&["b_second"])));
        check_position(&only_b, ("main.cpp", &main), ("int b_second", "b_second"), None);
        // By declaration: the definition names the entity, whose first
        // declaration is in the header.
        let report = run(&dir, compat, &[], true, |fe| {
            let defs: Vec<DeclId> = fe
                .ast
                .decls
                .ids()
                .filter(|&d| fe.ast.decls.get(d).kind() == DeclKind::Function)
                .filter(|&d| fe.ast.definition(d) == Some(d))
                .collect();
            let set = StaySet { decls: &defs, ..StaySet::default() };
            let nominee = StayNominee::Decl(namespace(fe, &["legacy"]));
            let first = yes(fe.first_stay_declaration(nominee, &set));
            assert_eq!(first.decl, first.member);
            assert!(!defs.contains(&first.decl));
            assert_eq!(first.decl, fe.ast.first(defs[0]));
            first
        });
        let by_decl = report.value.unwrap();
        check_position(&by_decl, ("fwd.h", header), ("int a_first", "a_first"), Some(1));
        assert_eq!(by_decl.key, first.key);
    }
    // A friend in a class template's pattern declares the entity first; the
    // namespace-scope declaration listed by `DeclId` is not its first
    // declaration in the redeclaration chain, but is the same entity.
    let friend = format!(
        "{LIBRARY}namespace legacy {{
  template<class T> struct Pal {{ friend int pal_fn(int); }};
  int pal_fn(int);
}}
"
    );
    std::fs::write(dir.join("main.cpp"), &friend).unwrap();
    for compat in [19, 22] {
        let report = run(&dir, compat, &[], true, |fe| {
            let listed = declared(fe, &friend, "  int pal_fn", "pal_fn");
            let set = StaySet { decls: &[listed], ..StaySet::default() };
            let first =
                yes(fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set));
            assert_ne!(first.decl, listed);
            first
        });
        let first = report.value.unwrap();
        check_position(&first, ("main.cpp", &friend), ("friend int pal_fn", "pal_fn"), None);
    }
    // A member function body is parsed after the class, so the block-scope
    // declaration in it is created after the later member but comes first
    // in the unit.
    let late = format!(
        "{LIBRARY}namespace legacy {{
  struct Kept {{ int g() {{ extern int blockstay; return blockstay; }} int member(); }};
}}
"
    );
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let first = yes(answer(&dir, compat, &late, &[], &plan.keys(&["member", "blockstay"])));
        check_position(&first, ("main.cpp", &late), ("int blockstay", "blockstay"), None);
    }
}

#[test]
fn names_the_instance_of_a_header_included_twice() {
    let dir = scratch("stay-twice");
    // No include guard: the first inclusion declares nothing.
    let header = "namespace legacy {\n#ifdef WANT\nint twice_stay();\n#endif\n}\n";
    let main = format!(
        "#include \"twice.h\"
{LIBRARY}#define WANT
#include \"twice.h\"
"
    );
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let files = [("twice.h", header)];
        let first = yes(answer(&dir, compat, &main, &files, &plan.keys(&["twice_stay"])));
        let line = line_of(&main, "#define WANT") + 1;
        check_position(&first, ("twice.h", header), ("int twice_stay", "twice_stay"), Some(line));
    }
}

#[test]
fn finds_stayers_declared_in_every_form() {
    let dir = scratch("stay-forms");
    let header = "namespace legacy { int header_stay(); }\n";
    let cases: &[(&str, &str, (&str, &str))] = &[
        // A friend declaration inhabits the innermost enclosing namespace
        // ([namespace.memdef]/3) even though ordinary lookup does not find
        // it there.
        (
            "namespace legacy { struct X { friend void hidden(X); }; }",
            "hidden",
            ("void hidden", "hidden"),
        ),
        // A macro expansion: the position is the macro invocation.
        (
            "#define DECLARE(name) int name();\nnamespace legacy { DECLARE(by_macro) }",
            "by_macro",
            ("DECLARE(by_macro)", "DECLARE"),
        ),
        ("namespace legacy { extern \"C\" int c_stay(); }", "c_stay", ("int c_stay", "c_stay")),
        (
            "namespace legacy { template<class T> struct Tmpl {}; }
namespace legacy { template<> struct Tmpl<int> {}; }",
            "Tmpl<int>",
            ("struct Tmpl<int>", "Tmpl"),
        ),
        (
            "namespace legacy { template<class T> struct Tmpl {}; }
template<class T> struct legacy::Tmpl<T*> {};",
            "Tmpl<T*>",
            ("Tmpl<T*>", "Tmpl"),
        ),
        (
            "namespace legacy { template<class T> struct Tmpl {}; }
template struct legacy::Tmpl<long>;",
            "Tmpl<long>",
            ("Tmpl<long>", "Tmpl"),
        ),
        (
            "namespace legacy { using other::thing; }",
            "using thing",
            ("using other::thing", "thing"),
        ),
        // A block-scope `extern` declaration inhabits the innermost
        // enclosing namespace ([dcl.meaning.general]/3).
        (
            "namespace legacy { inline int g() { extern int blockstay; return blockstay; } }",
            "blockstay",
            ("int blockstay", "blockstay"),
        ),
        // A member of a staying class.
        ("namespace legacy { struct Kept { int member(); }; }", "member", ("int member", "member")),
    ];
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        for &(text, stay, (phrase, name)) in cases {
            let main = format!("{LIBRARY}{text}\n");
            let first = yes(answer(&dir, compat, &main, &[], &plan.keys(&[stay])));
            check_position(&first, ("main.cpp", &main), (phrase, name), None);
        }
        // A header included after the directive.
        let main = format!("{LIBRARY}#include \"late.h\"\n");
        let files = [("late.h", header)];
        let first = yes(answer(&dir, compat, &main, &files, &plan.keys(&["header_stay"])));
        let line = line_of(&main, "#include \"late.h\"");
        check_position(&first, ("late.h", header), ("int header_stay", "header_stay"), Some(line));
    }
}

#[test]
fn takes_the_nominee_and_members_by_key_under_a_namespace_rule() {
    let dir = scratch("stay-rename");
    // The plan keys the members after a move of `legacy` to `acme`; this
    // unit still declares them in `legacy`.
    let moved = "namespace acme { int now(); namespace sys { int later(); } }\n";
    let main = format!("{LIBRARY}namespace legacy {{ namespace sys {{ int later(); }} }}\n");
    let rename = NamespaceRename { from: &["legacy"], to: &["acme"] };
    for compat in [19, 22] {
        std::fs::write(dir.join("main.cpp"), moved).unwrap();
        let report = run(&dir, compat, &[], false, |fe| {
            let acme = namespace(fe, &["acme"]);
            let key = |phrase, name| {
                let d = declared(fe, moved, phrase, name);
                decl_identity_key(fe.ast, fe.sm, d, None).unwrap()
            };
            (decl_identity_key(fe.ast, fe.sm, acme, None).unwrap(), key("int later", "later"))
        });
        let (nominee, later) = report.value.unwrap();
        std::fs::write(dir.join("main.cpp"), &main).unwrap();
        let report = run(&dir, compat, &[], true, |fe| {
            let keys = [later.clone()];
            let set = StaySet { keys: &keys, rename: Some(rename), ..StaySet::default() };
            let renamed = fe.first_stay_declaration(StayNominee::Key(&nominee), &set);
            let plain = StaySet { keys: &keys, ..StaySet::default() };
            // Without the rule, no namespace of this unit has the key.
            let unrenamed = fe.first_stay_declaration(StayNominee::Key(&nominee), &plain);
            (renamed, unrenamed)
        });
        let (renamed, unrenamed) = report.value.unwrap();
        let first = yes(renamed);
        check_position(&first, ("main.cpp", &main), ("int later", "later"), None);
        assert_eq!(first.key, Some(later.clone()));
        assert_eq!(unrenamed, FirstStayDeclaration::No);
    }
}

#[test]
fn refuses_a_declaration_without_a_key() {
    let dir = scratch("stay-unkeyable");
    // A structured binding inhabits the namespace and has no key. Internal
    // entities and an unnamed class (and its members) have no key in any
    // parse, a using-directive declares no entity, and implicit deduction
    // guides and a class template's friends are not found through the
    // namespace by name.
    let internal = format!(
        "{LIBRARY}namespace legacy {{
  static int hidden_count;
  namespace {{ int unnamed_member; using Alias = int; }}
  struct {{ int x; int get() {{ return x; }} }} unnamed_object;
  using namespace other;
  template<class T> struct Box {{ Box(T) {{}} }};
  Box boxed{{1}};
  template<class T> struct Pal {{ friend void touch(Pal) {{}} }};
  Pal<int> pal;
}}
"
    );
    let binding = format!(
        "{LIBRARY}namespace legacy {{ struct P {{ int a, b; }}; auto [pa, pb] = P{{}}; }}\n"
    );
    let members = format!(
        "{LIBRARY}namespace legacy {{
  struct Holder {{ template<class T> void take(T, decltype([] {{}})); }};
  template<class T> T *keep(T *p) {{ return p; }}
}}
int use_local() {{ struct L {{}} l; return legacy::keep(&l) != nullptr; }}
"
    );
    let dependent = format!(
        "{LIBRARY}namespace legacy {{ template<bool B> void ptr(void (*)() noexcept(B)) = delete; }}\n"
    );
    let closure = format!("{LIBRARY}namespace legacy {{ void take(decltype([] {{}})); }}\n");
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let stay = plan.keys(&["s0"]);
        assert_eq!(answer(&dir, compat, &internal, &[], &stay), FirstStayDeclaration::No);
        let FirstStayDeclaration::Unknown(StayUnknown::Unkeyable(_)) =
            answer(&dir, compat, &binding, &[], &stay)
        else {
            panic!("binding")
        };
        // Matching declarations decide without keys.
        assert_eq!(answer(&dir, compat, &binding, &[], &[]), FirstStayDeclaration::No);
        // A member function template whose parameter is the type of a
        // lambda in an unevaluated operand, and an instantiation of a
        // function template for a local class, have no key; the member
        // stays with its class and the instantiation follows its template.
        assert_eq!(answer(&dir, compat, &members, &[], &stay), FirstStayDeclaration::No);
        // Reduced from a standard library header: a function template
        // whose parameter type has a value-dependent exception
        // specification has no key, and neither has its pattern; the
        // template is reported.
        std::fs::write(dir.join("main.cpp"), &dependent).unwrap();
        let report = run(&dir, compat, &[], true, |fe| {
            let set = StaySet { keys: &stay, ..StaySet::default() };
            let answer =
                fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set);
            let FirstStayDeclaration::Unknown(StayUnknown::Unkeyable(d)) = answer else {
                panic!("{answer:?}")
            };
            fe.ast.decls.get(d).kind()
        });
        assert_eq!(report.value, Some(DeclKind::FunctionTemplate));
        // A namespace-scope function whose parameter is the type of a
        // lambda in an unevaluated operand has no key either.
        std::fs::write(dir.join("main.cpp"), &closure).unwrap();
        let report = run(&dir, compat, &[], true, |fe| {
            let set = StaySet { keys: &stay, ..StaySet::default() };
            let answer =
                fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set);
            let FirstStayDeclaration::Unknown(StayUnknown::Unkeyable(d)) = answer else {
                panic!("{answer:?}")
            };
            let node = fe.ast.decls.get(d);
            (node.kind(), node.name().as_ident().map(|x| fe.ast.symbols().as_str(x).to_owned()))
        });
        assert_eq!(report.value, Some((DeclKind::Function, Some("take".to_owned()))));
        // A declared stayer decides the answer.
        let with_stayer = format!("{binding}namespace legacy {{ int s0(); }}\n");
        let first = yes(answer(&dir, compat, &with_stayer, &[], &stay));
        check_position(&first, ("main.cpp", &with_stayer), ("int s0", "s0"), None);
    }
}

#[test]
fn answers_unknown_when_the_unit_is_incomplete() {
    let dir = scratch("stay-incomplete");
    let stayer = format!("{LIBRARY}namespace legacy {{ int s0(); }}\n");
    for compat in [19, 22] {
        let plan = plan(&dir, compat);
        let keys = plan.keys(&["s0"]);
        let set = StaySet { keys: &keys, ..StaySet::default() };
        // The query of a unit cut short needs the closure called on it
        // (WP-5444); the option changes nothing on a complete unit.
        let query_with = |main: &str, extra: &[&str], record: bool, call_on_cut_short: bool| {
            std::fs::write(dir.join("main.cpp"), main).unwrap();
            let mut opts = options(&dir, record);
            opts.call_on_cut_short = call_on_cut_short;
            run_with(&dir, compat, extra, opts, |fe| {
                let legacy = namespace(fe, &["legacy"]);
                fe.first_stay_declaration(StayNominee::Decl(legacy), &set)
            })
        };
        let query =
            |main: &str, extra: &[&str], record: bool| query_with(main, extra, record, true);
        let unknown = |reason| FirstStayDeclaration::Unknown(reason);
        // The stayer is declared before each defect: still Unknown.
        let fatal_text = format!("{stayer}int bad = nope;\nint more;\n");
        let report = query_with(&fatal_text, &["-Wfatal-errors"], true, false);
        assert!(report.fatal);
        assert_eq!(report.value, None, "a unit cut short is withheld by default");
        let report = query(&fatal_text, &["-Wfatal-errors"], true);
        assert!(report.fatal);
        assert_eq!(report.value, Some(unknown(StayUnknown::StoppedEarly)));
        let report = query(&format!("{stayer}#include \"missing.h\"\n"), &[], true);
        assert!(report.fatal);
        assert_eq!(report.value, Some(unknown(StayUnknown::PreprocessingError)));
        let report = query(&format!("{stayer}#error stop here\n"), &[], true);
        assert_eq!(report.value, Some(unknown(StayUnknown::PreprocessingError)));
        let report = query(&format!("{stayer}int bad = undeclared_name;\n"), &[], true);
        assert!(report.errors > 0);
        assert_eq!(report.value, Some(unknown(StayUnknown::Errors)));
        let report = query(&stayer, &[], false);
        assert_eq!(report.value, Some(unknown(StayUnknown::NoRecord)));
        // The query itself answers when nothing is wrong.
        let report = query(&stayer, &[], true);
        assert!(matches!(report.value, Some(FirstStayDeclaration::Yes(_))));
        // Not a namespace.
        std::fs::write(dir.join("main.cpp"), &stayer).unwrap();
        let report = run(&dir, compat, &[], true, |fe| {
            let moved = fe
                .ast
                .decls
                .ids()
                .find(|&d| fe.ast.decls.get(d).kind() == DeclKind::CXXRecord)
                .unwrap();
            fe.first_stay_declaration(StayNominee::Decl(moved), &set)
        });
        assert_eq!(report.value, Some(unknown(StayUnknown::NotNamespace)));
        // An id past the unit's declarations is no namespace; the last
        // declaration of the unit is a valid nominee and member.
        let last = |tail: &str| {
            std::fs::write(dir.join("main.cpp"), format!("{stayer}{tail}")).unwrap();
            run(&dir, compat, &[], true, |fe| {
                let len = u32::try_from(fe.ast.decls.len()).unwrap();
                let end = DeclId::new(len);
                let legacy = StayNominee::Decl(namespace(fe, &["legacy"]));
                let by_decl = StaySet { decls: &[end], ..StaySet::default() };
                (
                    fe.ast.decls.get(end).kind(),
                    fe.first_stay_declaration(StayNominee::Decl(DeclId::new(len + 1)), &set),
                    fe.first_stay_declaration(StayNominee::Decl(end), &set),
                    fe.first_stay_declaration(legacy, &by_decl),
                )
            })
            .value
            .unwrap()
        };
        let (kind, past, end, _) = last("namespace legacy {}\n");
        assert_eq!(kind, DeclKind::Namespace);
        assert_eq!(past, unknown(StayUnknown::NotNamespace));
        assert!(matches!(end, FirstStayDeclaration::Yes(_)), "{end:?}");
        let (kind, _, _, by_decl) = last("namespace legacy { int last_var; }\n");
        assert_eq!(kind, DeclKind::Var);
        assert!(matches!(by_decl, FirstStayDeclaration::Yes(_)), "{by_decl:?}");
    }
}

fn kiln(dir: &Path, args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .arg("--driver-mode=g++")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn answers_unknown_for_precompiled_and_module_input() {
    let dir = scratch("stay-precompiled");
    std::fs::write(dir.join("prefix.h"), "namespace legacy { int s0(); }\n").unwrap();
    std::fs::write(
        dir.join("m.cppm"),
        "export module stay_module;\nexport namespace legacy { int s0(); }\n",
    )
    .unwrap();
    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        let plan = plan(&dir, compat);
        let keys = plan.keys(&["s0"]);
        let set = StaySet { keys: &keys, ..StaySet::default() };
        kiln(
            &dir,
            &["-std=c++20", &compat_flag, "-x", "c++-header", "prefix.h", "-o", "prefix.pch"],
        );
        kiln(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-fkiln-bmi-image",
                "--precompile",
                "m.cppm",
                "-o",
                "m.pcm",
            ],
        );
        let query = |main: &str, extra: &[&str]| {
            std::fs::write(dir.join("main.cpp"), main).unwrap();
            let report = run(&dir, compat, extra, true, |fe| {
                fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set)
            });
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
            report.value.unwrap()
        };
        // The front-end entry refuses a precompiled header, so no query runs
        // on a unit that read one.
        std::fs::write(dir.join("main.cpp"), "namespace legacy { int moved_fn(); }\n").unwrap();
        let report = run(&dir, compat, &["-include-pch", "prefix.pch"], true, |fe| {
            fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set)
        });
        assert!(report.value.is_none() && report.errors > 0, "{:?}", report.first_error);
        assert_eq!(
            query(
                "import stay_module;\nnamespace legacy { int moved_fn(); }\n",
                &["-fkiln-bmi-image", "-fmodule-file=stay_module=m.pcm"],
            ),
            FirstStayDeclaration::Unknown(StayUnknown::Module)
        );
        // A module unit itself.
        assert_eq!(
            query("export module own;\nexport namespace legacy { int moved_fn(); }\n", &[]),
            FirstStayDeclaration::Unknown(StayUnknown::Module)
        );
    }
}

/// A header unit imported from its module file: its declarations come from
/// the image, which the walk does not read.
#[test]
fn answers_unknown_for_an_imported_header_unit() {
    let dir = scratch("stay-header-unit");
    std::fs::write(dir.join("hu.h"), "namespace legacy { int s0(); }\n").unwrap();
    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        let plan = plan(&dir, compat);
        let keys = plan.keys(&["s0"]);
        let set = StaySet { keys: &keys, ..StaySet::default() };
        kiln(&dir, &["-std=c++20", &compat_flag, "-fmodule-header", "hu.h", "-o", "hu.pcm"]);
        std::fs::write(
            dir.join("main.cpp"),
            "import \"hu.h\";\nnamespace legacy { int moved_fn(); }\n",
        )
        .unwrap();
        let report = run(&dir, compat, &["-fmodule-file=hu.pcm"], true, |fe| {
            fe.first_stay_declaration(StayNominee::Decl(namespace(fe, &["legacy"])), &set)
        });
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert_eq!(report.value, Some(FirstStayDeclaration::Unknown(StayUnknown::Module)));
    }
}
