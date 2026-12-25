//! A moved using-declaration competes with what is at the destination
//! target by target (WP-6524). Each form is also compiled as edited.
//! The `static_assert`s make a compiler check that the names of the edited
//! program mean the same entities.
use super::{
    DeclIdentityMove, DeclIdentityMoveError, FrontEnd, FrontEndOptions, NamespaceRename, RENAME,
    decl_identity_key, definition_candidates, definition_candidates_after_move, plain,
    run_front_end, scratch,
};
use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::DefinitionCandidates;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// What the query answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Ok,
    /// With the existing entity.
    Collision(&'static str),
    Ambiguous,
}

/// Who compiles the edited program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edited {
    All,
    Gcc,
    /// And kiln.
    Clang,
    Nobody,
}

struct Form {
    /// Declarations before `legacy`.
    world: String,
    /// The members of `legacy`, all selected.
    moved: String,
    /// Declarations and uses after it.
    tail: String,
    plan: Plan,
    edited: Edited,
}

fn form(world: &str, moved: &str, tail: &str, plan: Plan, edited: Edited) -> Form {
    Form { world: world.into(), moved: moved.into(), tail: tail.into(), plan, edited }
}

fn before(f: &Form) -> String {
    format!("{}\nnamespace legacy {{\n{}\n}}\n{}\n", f.world, f.moved, f.tail)
}

fn after(f: &Form) -> String {
    let rename = |text: &str| {
        text.replace("legacy::", "acme::").replace("namespace legacy ", "namespace acme ")
    };
    format!("{}\nnamespace acme {{\n{}\n}}\n{}\n", f.world, rename(&f.moved), rename(&f.tail))
}

/// Splices need C++26, which most of the compilers beside kiln do not have.
fn is_spliced(text: &str) -> bool {
    text.contains("[:")
}

fn front_end<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> (Option<T>, bool) {
    std::fs::write(path, text).unwrap();
    let mut args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    if is_spliced(text) {
        args.extend(["-std=c++26", "-freflection"].map(String::from));
    }
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    (report.value, report.errors == 0)
}

fn name(ast: &Ast, d: DeclId) -> String {
    let mut parts = Vec::new();
    let mut next = Some(d);
    while let Some(d) = next {
        parts.extend(ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s)));
        next = ast.semantic_parent(d);
    }
    parts.reverse();
    parts.join("::")
}

/// The target and introduction keys of every using-shadow, and of every
/// candidate of every qualified expression name.
type Keys = BTreeSet<(Box<[u8]>, Box<[u8]>)>;

fn candidates(
    fe: &FrontEnd<'_, '_>,
    plan: Option<&DeclIdentityMove<'_>>,
    id: WrittenRefId,
) -> Keys {
    let candidates = match plan {
        Some(plan) => definition_candidates_after_move(plan, id).unwrap(),
        None => definition_candidates(fe.ast, fe.sm, id, None).unwrap(),
    };
    let candidates = match candidates {
        DefinitionCandidates::Resolved(candidate) => vec![candidate],
        DefinitionCandidates::Closed(candidates) => candidates,
        DefinitionCandidates::Open(_) | DefinitionCandidates::None => Vec::new(),
    };
    candidates.into_iter().map(|c| (c.decl_key, c.found_key)).collect()
}

fn keys(fe: &FrontEnd<'_, '_>, plan: Option<&DeclIdentityMove<'_>>) -> Keys {
    let ast = fe.ast;
    let mut keys = Keys::new();
    for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::UsingShadow) {
        let target = ast.strip_shadow(d);
        keys.insert(plan.map_or_else(
            || (decl_identity_key(ast, fe.sm, target, None).unwrap_or_default(), plain(fe, d)),
            |plan| {
                (plan.declaration_key(target).unwrap_or_default(), plan.declaration_key(d).unwrap())
            },
        ));
    }
    for (id, _) in ast.written_refs.iter().filter(|(_, r)| r.role == RefRole::Expr) {
        keys.extend(candidates(fe, plan, id));
    }
    keys
}

fn selection(ast: &Ast) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() != DeclKind::UsingShadow
                && ast.semantic_parent(d).is_some_and(|parent| {
                    ast.decls.get(parent).kind() == DeclKind::Namespace
                        && name(ast, parent) == "legacy"
                })
        })
        .collect()
}

/// The installed ones.
fn compilers() -> &'static [&'static str] {
    static FOUND: OnceLock<Vec<&'static str>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let have = |tool: &&str| {
            let mut probe = Command::new(tool);
            probe.arg("--version").stdout(Stdio::null()).stderr(Stdio::null());
            probe.status().is_ok_and(|status| status.success())
        };
        ["clang++-19", "clang++-22", "g++-13", "g++-14"].into_iter().filter(have).collect()
    })
}

fn accepts(compiler: &str, path: &Path) -> bool {
    let mut command = Command::new(compiler);
    command.args(["-std=c++20", "-fsyntax-only", "-w"]).arg(path).stderr(Stdio::null());
    command.status().unwrap().success()
}

fn check(forms: &[Form], test: &str) {
    let dir = scratch(test);
    let path = dir.join("test.cpp");
    for f in forms {
        let (before, after) = (before(f), after(f));
        for compat in [19, 22] {
            let (moved, clean) = front_end(&path, &before, compat, |fe| {
                let ast = fe.ast;
                match DeclIdentityMove::new(ast, fe.sm, RENAME, &selection(ast), &[]) {
                    Ok(plan) => (String::from("ok"), Some(keys(fe, Some(&plan)))),
                    Err(DeclIdentityMoveError::DestinationCollision { existing, .. }) => {
                        (format!("collision {}", name(ast, existing)), None)
                    }
                    Err(DeclIdentityMoveError::DestinationAmbiguous { .. }) => {
                        (String::from("ambiguous"), None)
                    }
                    Err(e) => (format!("{e:?}"), None),
                }
            });
            assert!(clean, "{before}");
            let (answer, moved) = moved.unwrap();
            let expected = match f.plan {
                Plan::Ok => String::from("ok"),
                Plan::Collision(existing) => format!("collision {existing}"),
                Plan::Ambiguous => String::from("ambiguous"),
            };
            assert_eq!(answer, expected, "{before}");
            let (edited, clean) = front_end(&path, &after, compat, |fe| keys(fe, None));
            assert_eq!(clean, matches!(f.edited, Edited::All | Edited::Clang), "{after}");
            if let Some(moved) = moved {
                assert!(moved == edited.unwrap(), "other keys at {compat} than\n{after}");
            }
        }
        for compiler in compilers() {
            let expected = match f.edited {
                Edited::All => true,
                Edited::Gcc => compiler.starts_with("g++"),
                Edited::Clang => compiler.starts_with("clang++"),
                Edited::Nobody => false,
            };
            assert_eq!(accepts(compiler, &path), expected, "{compiler}\n{after}");
        }
    }
}

const FUNCTIONS: &str = "
namespace other { constexpr int f(long) { return 1; } constexpr int h(int) { return 2; } }";

fn functions(acme: &str) -> String {
    format!("{FUNCTIONS}\nnamespace acme {{ {acme} }}")
}

/// A declaration, the name it introduces and a use of it.
const KINDS: [(&str, &str, &str); 10] = [
    ("struct S { int d; };", "S", "sizeof(legacy::S) == 4"),
    ("template <class T> struct V { T d[3]; };", "V", "sizeof(legacy::V<char>) == 3"),
    ("enum class E { A = 4 };", "E", "int(legacy::E::A) == 4"),
    ("enum U { A = 4 };", "A", "legacy::A == 4"),
    ("inline constexpr int v = 7;", "v", "legacy::v == 7"),
    ("template <class T> inline constexpr int s = sizeof(T);", "s", "legacy::s<int> == 4"),
    ("typedef int T;", "T", "sizeof(legacy::T) == 4"),
    ("template <class T> using P = T *;", "P", "sizeof(legacy::P<int>) == sizeof(int *)"),
    ("template <class T> concept Q = sizeof(T) == 4;", "Q", "legacy::Q<int> && !legacy::Q<char>"),
    ("constexpr int g(int) { return 8; }", "g", "legacy::g(1) == 8"),
];

#[test]
fn a_using_declaration_does_not_collide_with_its_own_targets() {
    use Edited::All;
    use Plan::Ok;
    let program = form(
        "namespace acme {
template <class To, class From> constexpr bool isa(const From &f) { return f.kind == To::K; }
struct Dep { int d; };
}",
        "using acme::isa;
using acme::Dep;
struct Token { int kind; static constexpr int K = 3; };
template <class T> constexpr int zip(const T &t) { return t.kind; }
template <class T> constexpr int go(const T &v) { return legacy::isa<Token>(v) + legacy::zip(v); }",
        "static_assert(legacy::go(legacy::Token{3}) == 4 && sizeof(legacy::Dep) == 4);",
        Ok,
        All,
    );
    let mut forms = vec![program];
    for (decl, name, test) in KINDS {
        let own = format!("using acme::{name};");
        let other = format!("using other::{name};");
        for (world, moved) in [
            (format!("namespace acme {{ {decl} }}"), &own),
            (format!("namespace acme {{ inline namespace v1 {{ {decl} }} }}"), &own),
            (format!("namespace other {{ {decl} }}\nnamespace acme {{ {other} }}"), &other),
            (format!("namespace other {{ {decl} }}\nnamespace acme {{ {other} }}"), &own),
        ] {
            forms.push(form(&world, moved, &format!("static_assert({test});"), Ok, All));
        }
        // Not a member yet: found through a using-directive, or named later.
        let enumerator = if name == "A" { "U::" } else { "" };
        let existing: &'static str =
            Box::leak(format!("other::{enumerator}{name}").into_boxed_str());
        for (early, late) in [("using namespace other;", ""), ("", &*other)] {
            forms.push(form(
                &format!("namespace other {{ {decl} }}\nnamespace acme {{ {early} }}"),
                &other,
                &format!("namespace acme {{ {late} }}\nstatic_assert({test});"),
                Plan::Collision(existing),
                All,
            ));
        }
    }
    check(&forms, "using-targets-same");
}

#[test]
fn another_entity_at_the_destination_is_still_a_collision() {
    use Edited::{All, Gcc, Nobody};
    let isa = "template <class To, class From> bool isa(const From &f)";
    let mut forms = vec![
        form(
            &format!(
                "namespace other {{ {isa} {{ return f.kind == To::K; }} }}
namespace acme {{ {isa} {{ return false; }} }}"
            ),
            "using other::isa;",
            "",
            Plan::Collision("acme::isa"),
            Nobody,
        ),
        form(
            "namespace other { struct Dep { int d; }; }
namespace acme { struct Dep { long d; }; }",
            "using other::Dep;",
            "",
            Plan::Collision("acme::Dep"),
            Nobody,
        ),
    ];
    for (decl, name, _) in KINDS {
        // Equal typedefs and the templates g++ accepts stay collisions too.
        let edited = match name {
            "T" => All,
            "P" | "Q" => Gcc,
            _ => Nobody,
        };
        let enumerator = if name == "A" { "U::" } else { "" };
        let existing = |ns: &str| -> &'static str {
            Box::leak(format!("{ns}::{enumerator}{name}").into_boxed_str())
        };
        let moved = format!("using other::{name};");
        forms.push(form(
            &format!("namespace other {{ {decl} }}\nnamespace acme {{ {decl} }}"),
            &moved,
            "",
            Plan::Collision(existing("acme")),
            edited,
        ));
        // The destination's own using-declaration of a third namespace.
        forms.push(form(
            &format!(
                "namespace other {{ {decl} }}\nnamespace third {{ {decl} }}
namespace acme {{ using third::{name}; }}"
            ),
            &moved,
            "",
            Plan::Collision(existing("third")),
            if name == "g" { All } else { edited },
        ));
    }
    let types = "namespace other { using T = int; }\nnamespace acme { typedef long T; }";
    forms.push(form(types, "using other::T;", "", Plan::Collision("acme::T"), Nobody));
    let class = "namespace other { struct S {}; }\nnamespace acme { using S = other::S; }";
    forms.push(form(class, "using other::S;", "", Plan::Collision("acme::S"), All));
    let templates = "namespace other { template <class T, int N> struct V {}; }
namespace acme { template <class T> struct V {}; }";
    forms.push(form(templates, "using other::V;", "", Plan::Collision("acme::V"), Nobody));
    check(&forms, "using-targets-other");
}

// Another overload at the destination: a call through either namespace can
// choose it, or the moved one, in the edited text.
#[test]
fn an_overload_of_the_destination_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let f_test = "static_assert(legacy::f(1) == 3 && legacy::f(1l) == 1);";
    let h_test = "static_assert(legacy::h(1) == 2);";
    let both = functions("constexpr int f(int) { return 3; } using other::f;");
    let forms = [
        form(&both, "using acme::f;", f_test, Ok, All),
        // Not a target: declared after the using-declaration.
        form(
            &both,
            "using acme::f;",
            &format!("namespace acme {{ constexpr int f(char) {{ return 6; }} }}\n{f_test}"),
            Collision("acme::f"),
            All,
        ),
        form(
            &both,
            "using other::f;",
            "static_assert(legacy::f(1l) == 1);",
            Collision("acme::f"),
            All,
        ),
        form(
            &functions("int h(int); int h(long);"),
            "using other::h;",
            "",
            Collision("acme::h"),
            Nobody,
        ),
        form(&functions("int h(long);"), "using other::h;", h_test, Collision("acme::h"), All),
        // The value of a call changes in both namespaces.
        form(
            &functions("constexpr int h(long) { return 6; }"),
            "using other::h;",
            "static_assert(legacy::h(1l) == 2 && acme::h(1) == 6);",
            Collision("acme::h"),
            Nobody,
        ),
        form(&functions("long h(int);"), "using other::h;", "", Collision("acme::h"), Nobody),
        form(
            &functions("int h(int) noexcept;"),
            "using other::h;",
            "",
            Collision("acme::h"),
            Nobody,
        ),
        form(
            &functions("template <class T> int h(T);"),
            "using other::h;",
            h_test,
            Collision("acme::h"),
            All,
        ),
        // One target of two competes.
        form(
            "namespace other { int k(int); int k(char); }\nnamespace acme { int k(char); }",
            "using other::k;",
            "",
            Collision("acme::k"),
            Nobody,
        ),
        form(
            "namespace acme { struct S { friend int k(S) { return 4; } }; }
namespace other { int k(acme::S); }",
            "using other::k;",
            "",
            Collision("acme::k"),
            Nobody,
        ),
        // [temp.over.link]: the return type and the head distinguish templates.
        form(
            "namespace other { template <class T> int k(T); }
namespace acme { template <class T> long k(T); template <class T, int N = 1> int k(T); }",
            "using other::k;",
            "",
            Collision("acme::k"),
            All,
        ),
        form(
            "extern \"C\" int c(int);
namespace other { extern \"C\" int c(int); }
namespace acme { extern \"C\" int c(int); }",
            "using other::c;",
            "int use() { return legacy::c(1); }",
            Collision("c"),
            All,
        ),
        // A using-directive brings another overload, which would be hidden.
        form(
            "namespace other { int k(long); }\nnamespace third { int k(int); }
namespace acme { using namespace other; using namespace third; }",
            "using other::k;",
            "",
            Collision("third::k"),
            All,
        ),
    ];
    check(&forms, "using-targets-functions");
}

// A header of using-declarations for the casting templates and the
// containers of another namespace, read before the classes are complete,
// and possibly before some of the overloads.
#[test]
fn a_header_of_using_declarations_moves_with_its_namespace() {
    let world = "
namespace acme {
template <class To, class From> constexpr bool isa(const From &v) { return To::classof(&v); }
template <class First, class Second, class... Rest, class From>
constexpr bool isa(const From &v) { return isa<First>(v) || isa<Second, Rest...>(v); }
template <class To, class From> constexpr const To &cast(const From &v) {
  return static_cast<const To &>(v);
}
template <class To, class From> constexpr const To *dyn_cast(const From *v);
template <class T> struct Opt { T *p; };
class StringRef;
class raw_ostream;
template <class T> class ArrayRef;
template <class T> class SmallVectorImpl;
template <class T> struct CalculateDefault { static constexpr unsigned value = 4; };
template <class T, unsigned N = CalculateDefault<T>::value> class SmallVector;
template <class T = void> struct function_ref;
}";
    let overloads = "
namespace acme {
template <class To, class From> constexpr To *cast(From *v) { return static_cast<To *>(v); }
template <class To, class From> constexpr Opt<To> cast(Opt<From> v) {
  return {static_cast<To *>(v.p)};
}
template <class To, class From> constexpr const To *dyn_cast(const From *v) {
  return isa<To>(*v) ? static_cast<const To *>(v) : nullptr;
}
template <class To, class From> constexpr To *dyn_cast(From *v) {
  return isa<To>(*v) ? static_cast<To *>(v) : nullptr;
}
}";
    let header = "
using acme::isa;
using acme::cast;
using acme::dyn_cast;
using acme::Opt;
using acme::StringRef;
using acme::raw_ostream;
using acme::ArrayRef;
using acme::SmallVectorImpl;
using acme::SmallVector;
using acme::function_ref;
class Writer;
raw_ostream &operator<<(raw_ostream &, const Writer &);";
    let tail = "
namespace acme {
class StringRef { const char *data; unsigned long size; };
class raw_ostream { int column; };
template <class T> class ArrayRef { const T *data; unsigned long size; };
template <class T> class SmallVectorImpl { T *begin; unsigned size, capacity; };
template <class T, unsigned N> class SmallVector : public SmallVectorImpl<T> { T inline_[N]; };
}
namespace legacy {
struct Decl {
  int kind;
  static constexpr bool classof(const Decl *) { return true; }
};
struct VarDecl : Decl { static constexpr bool classof(const Decl *d) { return d->kind == 1; } };
struct FieldDecl : Decl { static constexpr bool classof(const Decl *d) { return d->kind == 2; } };
class Writer { SmallVector<int> stack; ArrayRef<StringRef> names; raw_ostream *out; };
constexpr bool is_value(const Decl &d) { return legacy::isa<VarDecl, FieldDecl>(d); }
template <class T> constexpr int kind_of(const T *d) {
  if (const auto *v = legacy::dyn_cast<VarDecl>(d)) return v->kind;
  return isa<FieldDecl>(*d) ? legacy::cast<FieldDecl>(*d).kind + 10 : 0;
}
constexpr VarDecl var{{1}};
constexpr FieldDecl field{{2}};
static_assert(legacy::is_value(var) && legacy::is_value(field) && !legacy::is_value(Decl{3}));
static_assert(kind_of<Decl>(&var) == 1 && kind_of<Decl>(&field) == 12);
static_assert(sizeof(legacy::SmallVector<char>) == sizeof(SmallVectorImpl<char>) + 8);
}
int kind(const legacy::Decl &d) { return legacy::cast<legacy::VarDecl>(d).kind; }";
    let world = format!("{world}{overloads}");
    check(&[form(&world, header, tail, Plan::Ok, Edited::All)], "using-targets-header");

    // Overloads that the destination declares after the header compete with
    // it, although the edited text is valid.
    let dir = scratch("using-targets-header-later");
    let path = dir.join("test.cpp");
    let late = form(
        world.strip_suffix(overloads).unwrap(),
        header,
        &format!("{overloads}{tail}"),
        Plan::Collision("acme::cast"),
        Edited::All,
    );
    for compat in [19, 22] {
        let answer = refusal(&path, &before(&late), compat);
        assert_eq!(answer.as_deref(), Some("collision acme::cast"));
    }
    assert!(compiles(&path, &after(&late)));
}

/// The plan's error for `text`, with the names of its declarations.
fn answer(fe: &FrontEnd<'_, '_>, plan: Result<(), DeclIdentityMoveError>) -> Option<String> {
    plan.err().map(|e| match e {
        DeclIdentityMoveError::DestinationCollision { existing, .. } => {
            format!("collision {}", name(fe.ast, existing))
        }
        DeclIdentityMoveError::DestinationAmbiguous { .. } => String::from("ambiguous"),
        e => format!("{e:?}"),
    })
}

fn refusal(path: &Path, text: &str, compat: u8) -> Option<String> {
    let (refused, clean) = front_end(path, text, compat, |fe| {
        let plan = DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &selection(fe.ast), &[]);
        answer(fe, plan.map(|_| ()))
    });
    assert!(clean, "{text}");
    refused.unwrap()
}

fn compiles(path: &Path, text: &str) -> bool {
    let clean = [19, 22].map(|compat| front_end(path, text, compat, |_| ()).1);
    for compiler in compilers().iter().filter(|_| !is_spliced(text)) {
        assert_eq!(accepts(compiler, path), clean[0], "{compiler}\n{text}");
    }
    assert_eq!(clean[0], clean[1]);
    clean[0]
}

/// The candidates of every qualified call, in source order.
fn calls(fe: &FrontEnd<'_, '_>, plan: Option<&DeclIdentityMove<'_>>) -> Vec<Keys> {
    let rows = fe.ast.written_refs.iter().filter(|(_, r)| r.role == RefRole::Expr);
    let mut calls: Vec<_> =
        rows.map(|(id, row)| (row.range.lo, candidates(fe, plan, id))).collect();
    calls.retain(|(_, keys)| !keys.is_empty());
    calls.sort_by_key(|&(at, _)| at);
    calls.into_iter().map(|(_, keys)| keys).collect()
}

// The edit can put the using-declaration after an overload that its named
// namespace gained later. The plan holds for both places: a query differs
// from the edited parse only at a call the added function can change.
#[test]
fn an_overload_the_named_namespace_gained_later_does_not_refuse_the_plan() {
    let dir = scratch("using-targets-later");
    let path = dir.join("test.cpp");
    let using = |ns: &str| format!("namespace {ns} {{ using other::f; }}");
    let source = |ns: &str, early: &str, late: &str| {
        format!(
            "namespace acme {{}}
namespace other {{ constexpr int f(long) {{ return 1; }} }}
{early}
namespace other {{ constexpr int f(char) {{ return 6; }} }}
{late}
int kept() {{ return {ns}::f(1l); }}
int changed() {{ return {ns}::f('c'); }}
template <class T> int dependent(T t) {{ return {ns}::f(t); }}"
        )
    };
    for compat in [19, 22] {
        let (moved, clean) =
            front_end(&path, &source("legacy", &using("legacy"), ""), compat, |fe| {
                let ast = fe.ast;
                let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &selection(ast), &[]).unwrap();
                calls(fe, Some(&plan))
            });
        assert!(clean);
        let moved = moved.unwrap();
        let edited = |text: &str| {
            let (calls, clean) = front_end(&path, text, compat, |fe| calls(fe, None));
            assert!(clean, "{text}");
            calls.unwrap()
        };
        assert_eq!(moved, edited(&source("acme", &using("acme"), "")));
        let late = edited(&source("acme", "", &using("acme")));
        assert_eq!((moved.len(), late.len()), (3, 3));
        assert_eq!(moved[0], late[0]);
        assert_eq!(moved[1], moved[0]);
        assert!(late[1].is_disjoint(&moved[1]));
        // The dependent call has the added function and nothing else.
        assert_eq!(late[2], &moved[2] | &late[1]);
        assert_eq!(moved[2], moved[0]);
    }
}

/// The candidates of every qualified call after the move, and those of the
/// edited text.
fn both_calls(path: &Path, pre: &str, post: &str, compat: u8) -> (Vec<Keys>, Vec<Keys>) {
    let (moved, clean) = front_end(path, pre, compat, |fe| {
        let ast = fe.ast;
        let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &selection(ast), &[]).unwrap();
        calls(fe, Some(&plan))
    });
    assert!(clean, "{pre}");
    let (edited, clean) = front_end(path, post, compat, |fe| calls(fe, None));
    assert!(clean, "{post}");
    (moved.unwrap(), edited.unwrap())
}

/// World, moved members, the calls after them, and the number of calls.
type Calls = (String, String, &'static str, usize);

const ISA: &str = "template <class To, class From> constexpr bool isa(const From &f) { \
                   return f.kind == To::K; }";
const TOKEN: &str = "struct Token { int kind; static constexpr int K = 3; };";

/// The calls have the same keys after the move as in the edited text.
fn same_calls(test: &str, forms: &[Calls]) {
    let dir = scratch(test);
    let path = dir.join("test.cpp");
    for (world, moved, tail, count) in forms {
        let f = form(world, moved, tail, Plan::Ok, Edited::All);
        for compat in [19, 22] {
            let (moved, edited) = both_calls(&path, &before(&f), &after(&f), compat);
            assert_eq!(moved.len(), *count, "{}", before(&f));
            assert!(moved == edited, "other keys at {compat} than\n{}", after(&f));
        }
        assert!(compiles(&path, &after(&f)));
    }
}

// A using-declaration for a member of its own namespace, or of an inline
// namespace of it, is transparent for `found_key`. The place after the move
// decides, so a call has one key whether the moved using-declaration comes
// before it or not.
#[test]
fn a_using_declaration_of_its_own_namespace_is_transparent() {
    let in_template =
        "template <class T> constexpr int go(const T &v) { return legacy::isa<Token>(v); }";
    let forms = [
        // In a template that moves.
        (
            format!("namespace acme {{ {ISA} }}"),
            format!("using acme::isa; {TOKEN} {in_template}"),
            "",
            1,
        ),
        // Later calls in text that stays, with written template arguments.
        (
            format!("namespace acme {{ {ISA} {TOKEN} }}"),
            "using acme::isa;".into(),
            "using acme::Token;
template <class T> bool dependent(const T &v) { return acme::isa<Token>(v); }
bool written(Token v) { return acme::isa<Token>(v); }",
            2,
        ),
        (
            "namespace acme { int f(int); template <class T> int g(T); }".into(),
            "using acme::f; using acme::g;".into(),
            "int a() { return acme::f(1); }
int b() { return acme::g(1); }
template <class T> int c(T t) { return acme::f(t); }
int d() { return legacy::f(1); }",
            4,
        ),
        // A chain keeps the shadow that names another namespace.
        (
            "namespace other { int f(int); }\nnamespace acme { using other::f; }".into(),
            "using acme::f;".into(),
            "int a() { return acme::f(1); }\nint b() { return legacy::f(1); }",
            2,
        ),
        (
            "namespace other { int f(int); }".into(),
            "using other::f;\nusing legacy::f;".into(),
            "int a() { return legacy::f(1); }",
            1,
        ),
        (
            "namespace acme { int f(int); }\nnamespace alias = acme;".into(),
            "using alias::f; using ::acme::f;".into(),
            "int a() { return acme::f(1); }\nint b() { return legacy::f(1); }",
            2,
        ),
        // A redeclaration after it.
        (
            "namespace acme { int f(int); }".into(),
            "using acme::f;".into(),
            "namespace acme { int f(int); }
int a() { return acme::f(1); }\nint b() { return legacy::f(1); }",
            2,
        ),
        (
            "namespace acme { struct A {}; A operator+(A, A); }".into(),
            "extern \"C++\" { using acme::operator+; }".into(),
            "acme::A a(acme::A x) { return acme::operator+(x, x); }",
            1,
        ),
        // The target moves with it.
        (
            String::new(),
            "int f(int);\nusing legacy::f;".into(),
            "int a() { return legacy::f(1); }",
            1,
        ),
        // Another namespace stays visible.
        (
            "namespace other { int f(int); }\nnamespace acme { using other::f; }".into(),
            "using other::f;".into(),
            "int a() { return acme::f(1); }\nint b() { return legacy::f(1); }",
            2,
        ),
    ];
    same_calls("using-targets-calls", &forms);
}

#[test]
fn a_using_declaration_of_an_inline_namespace_member_is_transparent() {
    let forms = [
        // A member of an inline namespace of the destination.
        (
            "namespace acme { inline namespace v1 { int f(int); } }".into(),
            "using acme::f;".into(),
            "int a() { return acme::f(1); }\nint b() { return legacy::f(1); }",
            2,
        ),
        // Named in an inline namespace of the destination.
        (
            format!("namespace acme {{ inline namespace v1 {{ {ISA} }} {TOKEN} }}"),
            "using acme::v1::isa;".into(),
            "template <class T> bool dependent(const T &v) { return acme::isa<acme::Token>(v); }
bool written(acme::Token v) { return acme::isa<acme::Token>(v); }
bool inner(acme::Token v) { return acme::v1::isa<acme::Token>(v); }",
            3,
        ),
        (
            "namespace acme { inline namespace v1 { inline namespace v2 { int f(int); } } }".into(),
            "using acme::v1::v2::f; using acme::v1::f;".into(),
            "int a() { return acme::f(1); }\nint b() { return acme::v1::f(1); }
template <class T> int c(T t) { return acme::f(t); }",
            3,
        ),
        (
            "namespace acme { inline namespace v1 {} }
namespace acme { namespace v1 { int f(int); } }"
                .into(),
            "using acme::v1::f;".into(),
            "int a() { return acme::f(1); }\nint b() { return legacy::f(1); }",
            2,
        ),
        // An inline namespace that moves too.
        (
            String::new(),
            "inline namespace v1 { int f(int); }\nusing legacy::v1::f;".into(),
            "int a() { return legacy::f(1); }",
            1,
        ),
    ];
    same_calls("using-targets-inline", &forms);
}

#[test]
fn a_using_declaration_of_another_namespace_stays_in_found_key() {
    let dir = scratch("using-targets-visible");
    let path = dir.join("test.cpp");
    let visible = |keys: &Keys| keys.iter().all(|(decl, found)| decl != found);
    for compat in [19, 22] {
        // A nested namespace that is not inline, below and above an inline one.
        for world in [
            "namespace acme { namespace v1 { int f(int); } }",
            "namespace acme { namespace v1 { inline namespace v2 { int f(int); } } }",
            "namespace acme { inline namespace v2 { namespace v1 { int f(int); } } }",
        ] {
            let tail = "int a() { return acme::f(1); }\nint b() { return acme::v1::f(1); }";
            let f = form(world, "using acme::v1::f;", tail, Plan::Ok, Edited::All);
            // `acme::f` is declared by the edit alone.
            let pre = before(&f).replace(
                tail,
                "int a() { return legacy::f(1); }\nint b() { return acme::v1::f(1); }",
            );
            let (moved, edited) = both_calls(&path, &pre, &after(&f), compat);
            assert!(moved == edited && moved.len() == 2);
            assert!(visible(&moved[0]) && !visible(&moved[1]));
        }

        // An inline namespace has no members of the one around it, but a call
        // of `acme::f` finds the shadow there.
        let f = form(
            "namespace acme { int f(int); }",
            "inline namespace v1 { using acme::f; }",
            "int a() { return acme::f(1); }",
            Plan::Ok,
            Edited::All,
        );
        let (moved, edited) = both_calls(&path, &before(&f), &after(&f), compat);
        assert!(!visible(&moved[0]) && moved != edited);
        assert!(moved[0].iter().map(|k| &k.0).eq(edited[0].iter().map(|k| &k.0)));

        // A using-declaration of `acme` that stays elsewhere is no member of it.
        let f = form(
            "namespace acme { int f(int); }\nnamespace third { using acme::f; }",
            "struct Token {};",
            "int a() { return third::f(1); }",
            Plan::Ok,
            Edited::All,
        );
        let (moved, edited) = both_calls(&path, &before(&f), &after(&f), compat);
        assert!(moved == edited && moved.len() == 1 && visible(&moved[0]));
    }
}

// The namespace-wide query follows the same rule. It has no key for a
// function that was at the destination before, with or without a
// using-declaration.
#[test]
fn a_renamed_using_declaration_of_its_own_namespace_is_transparent() {
    let dir = scratch("using-targets-rename");
    let path = dir.join("test.cpp");
    let f = form(
        "namespace acme { int h(int); }\nnamespace other { int g(int); }",
        "int f(int); using legacy::f; using other::g; using acme::h;",
        "int a() { return legacy::f(1); }
int b() { return legacy::g(1); }
int c() { return legacy::h(1); }",
        Plan::Ok,
        Edited::All,
    );
    for compat in [19, 22] {
        let renamed = front_end(&path, &before(&f), compat, |fe| {
            let mut keys = Vec::new();
            let mut unkeyable = 0;
            for (id, _) in fe.ast.written_refs.iter() {
                match definition_candidates(fe.ast, fe.sm, id, Some(RENAME)) {
                    Ok(DefinitionCandidates::Resolved(c)) => {
                        keys.push(Keys::from([(c.decl_key, c.found_key)]));
                    }
                    Ok(_) => {}
                    Err(_) => unkeyable += 1,
                }
            }
            (keys, unkeyable)
        });
        let edited = front_end(&path, &after(&f), compat, |fe| calls(fe, None)).0.unwrap();
        let (keys, unkeyable) = renamed.0.unwrap();
        assert_eq!((edited.len(), unkeyable), (3, 1));
        assert!(keys == edited[..2]);
        let direct = |keys: &Keys| keys.iter().all(|(decl, found)| decl == found);
        assert!(direct(&edited[0]) && !direct(&edited[1]) && direct(&edited[2]));
    }
}

// An overload that the named namespace gained after the using-declaration.
// It matters to the plan only if the destination has it too.
#[test]
fn a_later_overload_at_the_destination_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let first = "constexpr int f(int) { return 1; }";
    let later = "constexpr int f(long) { return 6; }";
    let acme = format!("namespace acme {{ {first} }}");
    let own = format!("namespace acme {{ {later} }}");
    let other = format!("namespace other {{ {first} }}");
    let gains = format!("namespace other {{ {later} }}");
    let has = "namespace acme { using other::f; }";
    let changes = "static_assert(legacy::f(1l) == 1);";
    let keeps = "static_assert(legacy::f(1) == 1 && acme::f(1) == 1);";
    let own_long = "namespace acme { int f(long); }";
    let forms = [
        // The later call chooses the new overload in the edited text.
        form(&acme, "using acme::f;", &format!("{own}\n{changes}"), Collision("acme::f"), Nobody),
        // This one does not, but the plan does not judge calls.
        form(&acme, "using acme::f;", &format!("{own}\n{keeps}"), Collision("acme::f"), All),
        form(
            &format!("namespace acme {{ inline namespace v1 {{ {first} }} }}"),
            "using acme::v1::f;",
            &format!("namespace acme {{ inline namespace v1 {{ {later} }} }}\n{changes}"),
            Collision("acme::v1::f"),
            Nobody,
        ),
        form(
            &other,
            "using other::f;",
            &format!("{gains}\n{has}\n{changes}"),
            Collision("other::f"),
            Nobody,
        ),
        // The destination named the function before that.
        form(
            &format!("{other}\n{has}"),
            "using other::f;",
            &format!("{gains}\n{keeps}\n{changes}"),
            Ok,
            All,
        ),
        // It named the function before that, and the moved one has both.
        form(
            &format!("{other}\n{has}\n{gains}"),
            "using other::f;",
            "static_assert(acme::f(1l) == 1);",
            Collision("other::f"),
            Nobody,
        ),
        // Valid only while the using-declaration stands before the overload.
        form(
            &format!("{other}\nnamespace acme {{}}"),
            "using other::f;",
            &format!("namespace other {{ int f(long); }}\n{own_long}"),
            Collision("acme::f"),
            All,
        ),
        form(
            &format!("{other}\nnamespace acme {{ using namespace other; }}"),
            "using other::f;",
            &gains,
            Collision("other::f"),
            All,
        ),
    ];
    check(&forms, "using-targets-place");
}

// What the named namespace has by now is compared with the targets, also if
// the destination has exactly those.
#[test]
fn a_target_that_the_named_namespace_hides_or_repeats_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::{Ambiguous, Collision};
    let forms = [
        // `third::f` finds only the later function.
        form(
            "namespace other { constexpr int f(int) { return 1; } }
namespace third { using namespace other; }\nnamespace acme { using third::f; }",
            "using third::f;",
            "namespace third { constexpr int f(long) { return 6; } }
static_assert(legacy::f(1l) == 1);",
            Collision("third::f"),
            All,
        ),
        // It finds two with one signature.
        form(
            "namespace third { inline namespace v1 { constexpr int f(int) { return 1; } } }
namespace acme { using third::f; }",
            "using third::f;",
            "namespace third { constexpr int f(int) { return 6; } }
static_assert(legacy::f(1) == 1);",
            Collision("third::f"),
            All,
        ),
        // The same through an alias.
        form(
            "namespace third { inline namespace v1 { constexpr int f(int) { return 1; } } }
namespace alias = third;\nnamespace acme { using alias::f; }",
            "using alias::f;",
            "namespace third { constexpr int f(int) { return 6; } }",
            Collision("third::f"),
            All,
        ),
        // Ambiguous in the destination before the move.
        form(
            "namespace other { struct X {}; }\nnamespace p { int X; }\nnamespace q { int X; }
namespace acme { using namespace p; using namespace q; }",
            "using other::X;",
            "",
            Ambiguous,
            All,
        ),
        // No using-declaration moves: the destination has an overload by one.
        form(
            "namespace other { constexpr int h(long) { return 6; } }
namespace acme { using other::h; }",
            "constexpr int h(int) { return 1; }",
            "static_assert(legacy::h(1l) == 1);",
            Ambiguous,
            Nobody,
        ),
    ];
    check(&forms, "using-targets-named");
}

// Limit: the plan has no positions, so it cannot see this rejection.
#[test]
fn a_using_declaration_placed_before_its_target_is_not_seen() {
    let dir = scratch("using-targets-before");
    let path = dir.join("test.cpp");
    let before = "namespace acme { struct D {}; }\nnamespace legacy { using acme::D; }";
    for compat in [19, 22] {
        assert_eq!(refusal(&path, before, compat), None);
    }
    assert!(!compiles(&path, "namespace acme { using acme::D; struct D {}; }"));
    assert!(compiles(&path, "namespace acme { struct D {}; using acme::D; }"));
}

#[test]
fn a_using_enum_declaration_introduces_its_enumerators() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let e = "namespace other { enum class E { A = 4, B }; }\nnamespace acme";
    let uses = "static_assert(int(legacy::A) == 4 && int(legacy::B) == 5);";
    let own = "namespace acme { enum class E { A = 4, B };";
    let forms = [
        form(&format!("{own} using enum E; }}"), "using enum acme::E;", uses, Ok, All),
        // The destination has not all enumerators.
        form(&format!("{own} }}"), "using enum acme::E;", uses, Collision("acme::E"), All),
        form(
            &format!("{own} using E::A; }}"),
            "using enum acme::E;",
            uses,
            Collision("acme::E"),
            All,
        ),
        // Another qualifier.
        form(
            &format!("{own} using E::A; }}"),
            "using acme::E::A;",
            "",
            Collision("acme::E::A"),
            All,
        ),
        // The enumeration is not introduced, but the destination would have
        // its enumerators beside another entity of its name.
        form(
            &format!("{e} {{ struct E {{}}; }}"),
            "using enum other::E;",
            uses,
            Collision("acme::E"),
            All,
        ),
        form(
            &format!("{e} {{ int A; }}"),
            "using enum other::E;",
            "",
            Collision("acme::A"),
            Nobody,
        ),
        form(
            &format!("{e} {{ int B(int); }}"),
            "using enum other::E;",
            "",
            Collision("acme::B"),
            Nobody,
        ),
        form(
            &format!("{e} {{ enum class E {{ A, B }}; using enum E; }}"),
            "using enum other::E;",
            "",
            Collision("acme::E"),
            Nobody,
        ),
        // The named namespace has another enumeration of that name by now.
        // It is named instead if the using-declaration stands after it.
        form(
            "namespace other { enum class N { C = 1 }; }
namespace acme { using namespace other; }",
            "using enum acme::N;",
            "namespace acme { enum class N { C = 2 }; }\nstatic_assert(int(legacy::C) == 1);",
            Collision("acme::N"),
            All,
        ),
        // An enumeration without enumerators introduces nothing.
        form(
            "namespace other { enum class N {}; }\nnamespace acme { inline int N = 1; }",
            "using enum other::N;",
            "",
            Ok,
            All,
        ),
        // The enumerator hides a class, and what using-directives bring.
        form(
            &format!("{e} {{ struct A {{ char d[7]; }}; }}"),
            "using enum other::E;",
            "static_assert(sizeof(acme::A) == 7);",
            Collision("acme::A"),
            Nobody,
        ),
        form(
            "namespace other { enum class E { A = 4, B }; }\nnamespace p { int A; }
namespace q { int A; }\nnamespace acme { using namespace p; using namespace q; }",
            "using enum other::E;",
            uses,
            Ok,
            All,
        ),
        form(
            "namespace other { enum class E { A = 4, B }; }
namespace acme { inline namespace p { int A; } inline namespace q { int A; } }",
            "using enum other::E;",
            uses,
            Plan::Ambiguous,
            Nobody,
        ),
    ];
    check(&forms, "using-targets-enum");
}

// The destination has every enumerator, and something named like the
// enumeration.
#[test]
fn a_using_enum_declaration_beside_the_name_of_its_enumeration() {
    use Edited::All;
    use Plan::{Collision, Ok};
    let other = "namespace other { enum class E { A = 4, B }; }";
    let acme = |members: &str| format!("{other}\nnamespace acme {{ {members} }}");
    let uses = "static_assert(int(legacy::A) == 4 && int(legacy::B) == 5);";
    let using = "using enum other::E;";
    let forms = [
        // The qualifier still names the same enumeration.
        form(&acme("enum class E { C }; using enum other::E;"), using, uses, Ok, All),
        // It would name another one if it stood after that.
        form(
            &acme("using namespace other; using enum other::E;"),
            "using enum acme::E;",
            &format!("namespace acme {{ enum class E {{ C }}; }}\n{uses}"),
            Collision("acme::E"),
            All,
        ),
        // A typedef of it names the same.
        form(
            &acme("typedef other::E E; using enum other::E;"),
            "using enum acme::E;",
            uses,
            Ok,
            All,
        ),
        // Two entities have the name. The plan does not look further.
        form(
            &acme("inline namespace p { struct E {}; } inline namespace q { struct E {}; }"),
            using,
            uses,
            Plan::Ambiguous,
            All,
        ),
        // Named one by one, with another qualifier.
        form(&acme("using other::E::A; using other::E::B;"), using, uses, Ok, All),
    ];
    check(&forms, "using-targets-enum-name");
}

#[test]
fn a_nested_or_repeated_enumeration_introduces_its_enumerators() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let uses = "static_assert(int(legacy::A) == 4 && int(legacy::B) == 5);";
    let own = "namespace acme { enum class E { A = 4, B };";
    let forms = [
        // The enumerators hide what is around the destination.
        form(
            &format!("constexpr int A = 6;\n{own} }}"),
            "using enum acme::E;",
            "namespace acme { constexpr int a = int(A); }\nstatic_assert(acme::a == 6);",
            Collision("acme::E"),
            Nobody,
        ),
        // The destination names it too, but later.
        form(
            "namespace other { enum class E { A = 4, B }; }\nnamespace acme {}",
            "using enum other::E;",
            &format!("namespace acme {{ using enum other::E; }}\n{uses}"),
            Ok,
            All,
        ),
        // Named twice in the source namespace, or nested in a class.
        form(
            &format!("{own} using enum E; }}"),
            "using enum acme::E; using enum acme::E;",
            uses,
            Ok,
            All,
        ),
        form(
            "namespace acme { struct C { enum class E { A = 4, B }; }; }",
            "using enum acme::C::E;",
            uses,
            Ok,
            All,
        ),
        form(
            "namespace other { struct C { enum class E { A, B }; }; }\nnamespace acme { int B; }",
            "using enum other::C::E;",
            "",
            Collision("acme::B"),
            Nobody,
        ),
        form(
            "namespace acme { struct C { enum class E { A = 4, B }; }; using C::E::A; }",
            "using acme::C::E::A;",
            "static_assert(int(legacy::A) == 4);",
            Ok,
            All,
        ),
        form(&format!("{own} int A; }}"), "using acme::E::A;", "", Collision("acme::A"), Nobody),
    ];
    check(&forms, "using-targets-enum-nested");
}

// The destination has the target through a using-directive, or names it later.
// Its unqualified calls find an overload of the namespace around it, which
// the using-declaration hides.
#[test]
fn an_overload_around_the_destination_that_becomes_hidden_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let f = "constexpr int f(int) { return 1; }";
    let wide = "constexpr int f(long) { return 6; }";
    let other = format!("namespace other {{ {f} }}");
    let call = |value: i32| {
        format!(
            "namespace acme {{ constexpr int g() {{ return f(1l); }} }}
static_assert(acme::g() == {value});"
        )
    };
    let has = |member: &str| format!("namespace acme {{ {member} }}");
    let directive = has("using namespace other;");
    let using = "using other::f;";
    let forms = [
        form(
            &format!("{other}\n{wide}\n{directive}"),
            using,
            &call(6),
            Collision("other::f"),
            Nobody,
        ),
        // One that comes later.
        form(&format!("{other}\n{directive}"), using, wide, Collision("other::f"), All),
        // The destination names the target only after the call.
        form(
            &format!("{other}\n{wide}"),
            using,
            &format!("{}\n{}", call(6), has(using)),
            Collision("other::f"),
            Nobody,
        ),
        // Without that overload no call changes. The plan does not judge that.
        form(&format!("{other}\n{directive}"), using, &call(1), Collision("other::f"), All),
        // Hidden before the edit too.
        form(&format!("{other}\n{wide}\n{}", has(using)), using, &call(1), Ok, All),
    ];
    check(&forms, "using-targets-around");

    // Argument-dependent lookup finds a using-declaration, but nothing
    // through a using-directive.
    let world = "namespace acme { struct T {}; }
namespace other { constexpr int f(acme::T) { return 1; } }";
    let call =
        "namespace third { constexpr int f(...) { return 6; } constexpr int g = f(acme::T{}); }
static_assert(third::g == 6);";
    let forms = [
        form(&format!("{world}\n{directive}"), using, call, Collision("other::f"), Nobody),
        form(world, using, &format!("{call}\n{}", has(using)), Collision("other::f"), Nobody),
        // Limit, as before: a wrong `Ok` if the destination has nothing.
        form(world, using, call, Ok, Nobody),
    ];
    check(&forms, "using-targets-around-adl");
}

// The using-declaration names what the namespace had then. An entity that
// the namespace declares itself afterwards is no target of it.
#[test]
fn an_entity_the_named_namespace_declares_later_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::Collision;
    let mut forms = Vec::new();
    for (decl, name, _) in KINDS {
        let (again, edited) = match name {
            "T" => (decl, All),
            "A" => (decl, Edited::Clang),
            "P" => ("template <class T> using P = T &;", Nobody),
            _ => (decl, Nobody),
        };
        let enumerator = if name == "A" { "U::" } else { "" };
        let existing: &'static str =
            Box::leak(format!("acme::{enumerator}{name}").into_boxed_str());
        let using = format!("using acme::{name};");
        let later = format!("namespace acme {{ {again} }}");
        let world =
            format!("namespace other {{ {decl} }}\nnamespace acme {{ using namespace other; }}");
        forms.push(form(&world, &using, &later, Collision(existing), edited));
    }
    let f = "constexpr int f(int) { return 1; }";
    let again = "namespace acme { constexpr int f(int) { return 2; } }";
    let inline = format!("namespace acme {{ inline namespace v1 {{ {f} }} }}");
    let unnamed = format!("namespace acme {{ namespace {{ {f} }} }}");
    let use_f = "static_assert(legacy::f(1) == 1);";
    forms.extend([
        form(&inline, "using acme::f;", &format!("{again}\n{use_f}"), Collision("acme::f"), Nobody),
        // An overload that hides the target instead of joining it.
        form(
            &format!("namespace other {{ {f} }}\nnamespace acme {{ using namespace other; }}"),
            "using acme::f;",
            "namespace acme { int f(long); }",
            Collision("acme::f"),
            All,
        ),
        // An entity that makes the name ambiguous in the named namespace.
        form(
            "namespace third { inline namespace v1 { int v; } }
namespace acme { using third::v; }",
            "using third::v;",
            "namespace third { int v; }",
            Plan::Ambiguous,
            All,
        ),
        // The global namespace, and one that has it by a using-declaration.
        form(
            "namespace third { constexpr int v = 1; }
using namespace third;
namespace acme { using ::v; }",
            "using ::v;",
            "constexpr int v = 2;\nstatic_assert(legacy::v == 1);",
            Collision("v"),
            All,
        ),
        form(
            "namespace third { constexpr int v = 1; }
namespace mid { using namespace third; }
namespace acme { using mid::v; }",
            "using mid::v;",
            "namespace mid { constexpr int v = 2; }",
            Collision("mid::v"),
            All,
        ),
    ]);
    check(&forms, "using-targets-gained");

    // A member of an unnamed namespace has no key to compare.
    let dir = scratch("using-targets-gained-unnamed");
    let path = dir.join("test.cpp");
    let f = form(&unnamed, "using acme::f;", &format!("{again}\n{use_f}"), Collision(""), Nobody);
    let collision = Some(String::from("collision acme::f"));
    assert_eq!(
        [19, 22].map(|compat| refusal(&path, &before(&f), compat)),
        [collision.clone(), collision]
    );
    assert!(!compiles(&path, &after(&f)));
}

// [basic.scope.hiding]: a class and an enumeration are hidden where another
// entity of the name is declared or named by a using-declaration.
#[test]
fn a_hidden_class_or_enumeration_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let class = "struct x { int v; constexpr x(int) : v(1) {}
constexpr operator int() const { return v; } };";
    let small = "struct x { char d[1]; };";
    let int = "inline int x = 0;";
    let call = "constexpr int x(int) { return 2; }";
    let mut forms = Vec::new();
    for (tag, by, test) in [
        (small, int, "sizeof({}::x) == 1"),
        ("enum class x : char {};", int, "sizeof({}::x) == 1"),
        (class, call, "int({}::x(5)) == 1"),
    ] {
        let holds = |ns: &str| format!("static_assert({});", test.replace("{}", ns));
        // Hidden after the using-declaration was made.
        forms.push(form(
            &format!("namespace acme {{ {tag} }}"),
            "using acme::x;",
            &format!("{}\nnamespace acme {{ {by} }}", holds("legacy")),
            Collision("acme::x"),
            All,
        ));
        forms.push(form(
            &format!("namespace acme {{ {tag} }}"),
            "using acme::x;",
            &format!("namespace acme {{ {by} }}"),
            Collision("acme::x"),
            All,
        ));
        // Hidden by another target of the using-declaration.
        let both = format!("namespace other {{ {by} }}");
        let own = format!("namespace other {{ {tag} }}\nnamespace acme {{ using other::x; }}");
        forms.push(form(
            &format!("{own}\n{both}"),
            "using other::x;",
            &holds("acme"),
            Collision("other::x"),
            Nobody,
        ));
        // The destination has both.
        forms.push(form(
            &format!("namespace other {{ {tag} {by} }}\nnamespace acme {{ using other::x; }}"),
            "using other::x;",
            "",
            Ok,
            All,
        ));
    }
    // A class has no overload signature to compare.
    forms.push(form(
        "namespace other { struct x { int v; }; int x(int); }\nnamespace acme { int x(long); }",
        "using other::x;",
        "",
        Collision("acme::x"),
        All,
    ));
    check(&forms, "using-targets-hidden");
}

// A later `acme::f` finds the moved using-declaration instead of the
// destination's own declaration, and that has another `found_key`.
#[test]
fn a_target_named_another_way_at_the_destination_is_a_collision() {
    let f = "constexpr int f(int) { return 1; }";
    let own = format!("namespace acme {{ {f} }}\nnamespace mid {{ using acme::f; }}");
    let other = format!("namespace other {{ {f} }}\nnamespace alias = other;");
    let forms = [
        form(&own, "using mid::f;", "", Plan::Collision("acme::f"), Edited::All),
        form(
            &format!("{other}\nnamespace acme {{ using other::f; }}"),
            "using alias::f;",
            "",
            Plan::Collision("other::f"),
            Edited::All,
        ),
        form(
            &format!(
                "{other}\nnamespace mid {{ using other::f; }}\nnamespace acme {{ using other::f; }}"
            ),
            "using mid::f;",
            "",
            Plan::Collision("other::f"),
            Edited::All,
        ),
    ];
    check(&forms, "using-targets-route");
}

// Limit: a using-declaration that stays, after the moved one, names the moved
// one in the edited text, and the target itself before the edit.
#[test]
fn a_later_using_declaration_of_the_same_function_has_another_found_key() {
    let dir = scratch("using-targets-stays");
    let path = dir.join("test.cpp");
    let third = "namespace third { using acme::f; }";
    let acme = "namespace acme { constexpr int f(int) { return 1; } }";
    let call = "int a() { return third::f(1); }";
    for compat in [19, 22] {
        for (world, tail, same) in [
            (format!("{acme}\n{third}"), call.to_string(), true),
            (acme.to_string(), format!("{third}\n{call}"), false),
        ] {
            let f = form(&world, "using acme::f;", &tail, Plan::Ok, Edited::All);
            let (moved, edited) = both_calls(&path, &before(&f), &after(&f), compat);
            assert_eq!((moved.len(), edited.len()), (1, 1));
            assert_eq!(moved == edited, same);
            assert!(moved[0].iter().map(|k| &k.0).eq(edited[0].iter().map(|k| &k.0)));
            // Both parses give the keys of a using-declaration of `third`.
            for keys in [&moved, &edited] {
                assert!(keys[0].iter().all(|(decl, found)| decl != found));
            }
        }
    }
}

// The first component of the qualifier is looked up from the destination.
#[test]
fn a_destination_name_that_captures_the_qualifier_is_a_collision() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let f = |n: i32| format!("constexpr int f(int) {{ return {n}; }}");
    let third = format!("namespace third {{ {} }}", f(1));
    let nested = format!("namespace acme {{ namespace third {{ {} }} }}", f(2));
    let test = "static_assert(legacy::f(1) == 1);";
    let both = format!("{third}\n{nested}");
    let forms = [
        form(&both, "using third::f;", test, Collision("acme::third"), Nobody),
        form(&both, "using ::third::f;", test, Ok, All),
        form(&third, "using third::f;", &format!("{nested}\n{test}"), Ok, All),
        form(
            "enum class E { A = 1 };\nnamespace acme { enum class E { A = 2 }; }",
            "using enum E;",
            "static_assert(int(legacy::A) == 1);",
            Collision("acme::E"),
            Nobody,
        ),
        form(
            "enum class E { A = 1 };\nnamespace acme { enum class E { A = 2 }; }",
            "using E::A;",
            "static_assert(int(legacy::A) == 1);",
            Collision("acme::E"),
            Nobody,
        ),
    ];
    check(&forms, "using-targets-qualifier");

    // Refused although the edited text means the same: the name finds another
    // declaration, and the edited text's shadow has another qualifier. Main
    // accepted the first four.
    let dir = scratch("using-targets-qualifier-same");
    let path = dir.join("test.cpp");
    let alias = "namespace third = ::third;";
    let holds = "namespace third { using ::third::f; }";
    let e = "enum class E { A = 1 };";
    let has_e = "static_assert(int(legacy::A) == 1);";
    for (existing, using, test, collision) in [
        (alias, "using third::f;", test, "acme::third"),
        (holds, "using third::f;", test, "acme::third"),
        // The alias is only the first component.
        (alias, "using third::x::f;", test, "acme::third"),
        ("namespace third { using ::third::E; }", "using enum third::E;", has_e, "acme::third"),
        // The destination has the function too.
        ("using ::third::f; namespace third = ::third;", "using third::f;", test, "third::f"),
        (
            "using ::third::f; namespace third { using ::third::f; }",
            "using third::f;",
            test,
            "third::f",
        ),
        (
            "using ::third::f; namespace third { using namespace ::third; }",
            "using third::f;",
            test,
            "third::f",
        ),
    ] {
        let x = format!("namespace third::x {{ {} }}", f(1));
        let world =
            format!("namespace third {{ {} {e} }}\n{x}\nnamespace acme {{ {existing} }}", f(1));
        let f = form(&world, using, test, Collision(""), All);
        let refused = Some(format!("collision {collision}"));
        assert_eq!(
            [19, 22].map(|compat| refusal(&path, &before(&f), compat)),
            [refused.clone(), refused]
        );
        assert!(compiles(&path, &after(&f)));
    }

    // A `using enum` declaration names a typedef, not the enumeration.
    let world = "enum class E { A = 1 };\ntypedef E D;
namespace acme { enum class F { A = 2 }; typedef F D; }";
    let captured = form(world, "using enum D;", has_e, Collision("acme::D"), Nobody);
    let world = "enum class E { A = 1 };\ntypedef E D;";
    let kept = form(world, "using enum D;", has_e, Ok, All);
    check(&[captured, kept], "using-targets-qualifier-typedef");
}

#[test]
fn each_kind_of_first_component_can_be_captured() {
    use Edited::{All, Nobody};
    use Plan::{Collision, Ok};
    let f = |n: i32| format!("constexpr int f(int) {{ return {n}; }}");
    let test = "static_assert(int(legacy::A) == 1);";
    let typedefs = "enum class E { A = 1 };\ntypedef E D;
namespace acme { enum class F { A = 2 }; typedef F D; }";
    let classes = "struct S { enum class E { A = 1 }; };
namespace acme { struct S { enum class E { A = 2 }; }; }";
    let deep = format!("namespace third {{ namespace x {{ {} }} }}", f(1));
    let forms = [
        form(typedefs, "using D::A;", test, Collision("acme::D"), Nobody),
        form(classes, "using enum S::E;", test, Collision("acme::S"), Nobody),
        // The components after it do not matter.
        form(
            &format!("{deep}\nnamespace acme {{ namespace third {{ using ::third::x::f; }} }}"),
            "using third::x::f;",
            "",
            Collision("acme::third"),
            Nobody,
        ),
        // No name before `::`.
        form(
            &format!("namespace third {{ {} }}\nnamespace acme {{ int third; }}", f(1)),
            "using third::f;",
            "static_assert(legacy::f(1) == 1);",
            Ok,
            All,
        ),
        // The source namespace has the name itself, and it moves.
        form(
            &format!("namespace third {{ {} }}\nnamespace acme {{}}", f(2)),
            &format!("namespace third {{ {} }}\nusing third::f;", f(1)),
            "static_assert(legacy::f(1) == 1);",
            Ok,
            All,
        ),
    ];
    check(&forms, "using-targets-qualifier-kinds");
}

// The name finds another namespace, or more in it than the source had.
#[test]
fn a_qualifier_with_other_members_at_the_destination_is_a_collision() {
    use Edited::Nobody;
    use Plan::Collision;
    let third = "namespace third { constexpr int f(int) { return 1; } }";
    let test = "static_assert(legacy::f(1l) == 1);";
    let forms = [
        // Ambiguous there.
        form(
            &format!(
                "{third}\nnamespace acme {{ inline namespace p {{ namespace third {{}} }}
inline namespace q {{ namespace third {{}} }} }}"
            ),
            "using third::f;",
            test,
            Collision("acme::p::third"),
            Nobody,
        ),
        // It has the target and an overload.
        form(
            &format!(
                "{third}\nnamespace acme {{ namespace third {{ using ::third::f;
constexpr int f(long) {{ return 6; }} }} }}"
            ),
            "using third::f;",
            test,
            Collision("acme::third"),
            Nobody,
        ),
        // The name is that of the alias, not of the namespace.
        form(
            &format!(
                "{third}\nnamespace alias = third;
namespace acme {{ namespace alias {{ constexpr int f(int) {{ return 2; }} }} }}"
            ),
            "using alias::f;",
            test,
            Collision("acme::alias"),
            Nobody,
        ),
        form(
            &format!("{third}\nnamespace acme {{ struct third {{ static int f(int); }}; }}"),
            "using third::f;",
            test,
            Collision("acme::third"),
            Nobody,
        ),
    ];
    check(&forms, "using-targets-qualifier-members");
}

// The namespace that captures the name can be around a destination that does
// not exist yet.
#[test]
fn a_name_around_a_new_destination_captures_the_qualifier() {
    let dir = scratch("using-targets-qualifier-around");
    let path = dir.join("test.cpp");
    let f = |n: i32| format!("constexpr int f(int) {{ return {n}; }}");
    let third = |n| format!("namespace third {{ {} }}", f(n));
    let e = |n: i32| format!("enum class E {{ A = {n} }};");
    let rename = NamespaceRename { from: &["legacy"], to: &["outer", "acme"] };
    let (using_f, using_e) = ("using third::f;", "using enum E;");
    for (first, inner, using, test, expected) in [
        (third(1), third(2), using_f, "f(1) == 1", "outer::third"),
        (third(1), String::new(), using_f, "f(1) == 1", "None"),
        (e(1), e(2), using_e, "int(A) == 1", "outer::E"),
        (e(1), String::new(), using_e, "int(A) == 1", "None"),
    ] {
        let world = format!("{first}\nnamespace outer {{ {inner} }}");
        let pre = format!("{world}\nnamespace legacy {{ {using} }}");
        for compat in [19, 22] {
            let (answer, clean) = front_end(&path, &pre, compat, |fe| {
                let ast = fe.ast;
                match DeclIdentityMove::new(ast, fe.sm, rename, &selection(ast), &[]) {
                    Err(DeclIdentityMoveError::DestinationCollision { existing, .. }) => {
                        name(ast, existing)
                    }
                    answer => format!("{:?}", answer.err()),
                }
            });
            assert!(clean);
            assert_eq!(answer.unwrap(), expected);
        }
        let moved = format!("namespace outer::acme {{ {using} static_assert({test}); }}");
        assert_eq!(compiles(&path, &format!("{world}\n{moved}")), expected == "None");
    }
}

/// The refusals of `legacy`'s move at both levels, and whether the existing
/// entity is of another unit, in `importer`, which imports a module `m` that
/// declares `members`.
fn refusals_with_module(test: &str, members: &str, importer: &str) -> [(Option<String>, bool); 2] {
    let dir = scratch(test);
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write("m.cppm", &format!("export module m;\nextern \"C++\" {{ {members} }}"));
    write("use.cpp", importer);
    [19, 22].map(|compat| {
        let compat = format!("-fclang-compat={compat}");
        let bmi = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["--driver-mode=g++", "-std=c++20", &compat])
            .args(["--precompile", "m.cppm", "-o", "m.pcm"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(bmi.status.success(), "{}", String::from_utf8_lossy(&bmi.stderr));
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(dir.clone());
        let args = ["-std=c++20", &compat, "-fmodule-file=m=m.pcm", "-fsyntax-only", "use.cpp"];
        let report = run_front_end("kiln++", &args.map(String::from), opts, |fe| {
            let ast = fe.ast;
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &selection(ast), &[]);
            let foreign = matches!(
                plan,
                Err(DeclIdentityMoveError::DestinationCollision { existing, .. })
                    if ast.modules.owner(existing).unit != 0
            );
            (answer(fe, plan.map(|_| ())), foreign)
        });
        let report = report.unwrap();
        assert_eq!(report.errors, 0);
        report.value.unwrap()
    })
}

// What a module declares can capture the name.
#[test]
fn an_imported_name_captures_the_qualifier() {
    let refusals = refusals_with_module(
        "using-targets-qualifier-module",
        "export namespace acme { namespace third { constexpr int f(int) { return 2; } } }",
        "import m;\nnamespace third { constexpr int f(int) { return 1; } }
namespace legacy { using third::f; }",
    );
    for refused in refusals {
        assert_eq!(refused, (Some(collision("acme::third")), true));
    }
}

// An import can stand after the using-declaration, and positions do not say
// so: `g` finds `::x` before the edit, `other::x` after it.
#[test]
fn an_imported_member_is_not_known_to_be_earlier() {
    let refusals = refusals_with_module(
        "using-targets-member-module",
        "export namespace other { inline int x(int) { return 1; } }
export namespace acme { using other::x; }",
        "namespace other { int x(int); }\ninline int x(int) { return 2; }
namespace legacy { using other::x; }\nnamespace acme { inline int g() { return x(1); } }
import m;",
    );
    for (refused, _) in refusals {
        assert_eq!(refused, Some(collision("other::x")));
    }
}

// The destination has the target, but does not export it. The moved
// using-declaration does: `g` finds `::x` before the edit, `other::x` after it.
#[test]
fn a_member_that_the_module_does_not_export_is_not_enough() {
    let refusals = refusals_with_module(
        "using-targets-member-not-exported",
        "export namespace other { inline int x(int) { return 1; } }
namespace acme { using other::x; }\nexport namespace legacy { using other::x; }",
        "import m;\ninline int x(int) { return 2; }\nnamespace acme { inline int g() { return x(1); } }",
    );
    for (refused, _) in refusals {
        assert_eq!(refused, Some(collision("other::x")));
    }
}

#[test]
fn a_target_of_the_global_namespace_is_like_any_other() {
    let f = "constexpr int f(int) { return 1; }";
    // An overload that the global namespace gained. The destination has it
    // only if it names the function after that.
    let later = "constexpr int f(char) { return 2; }";
    let has = "namespace acme { using ::f; }";
    let keeps = "static_assert(legacy::f(1) == 1 && acme::f(1) == 1);";
    let forms = [
        form(
            f,
            "using ::f;",
            &format!("{later}\n{has}\n{keeps}"),
            Plan::Collision("f"),
            Edited::All,
        ),
        form(
            &format!("{f}\n{has}"),
            "using ::f;",
            &format!("{later}\n{keeps}"),
            Plan::Ok,
            Edited::All,
        ),
    ];
    check(&forms, "using-targets-global");
    let call = "int a() { return ::f(1); }";
    same_calls(
        "using-targets-global-calls",
        &[(format!("{f}\nusing ::f;"), "struct Token {};".into(), call, 1)],
    );
    let dir = scratch("using-targets-global-plain");
    for compat in [19, 22] {
        let text = format!("{f}\nusing ::f;\n{call}");
        let (keys, clean) = front_end(&dir.join("test.cpp"), &text, compat, |fe| calls(fe, None));
        assert!(clean);
        assert!(keys.unwrap()[0].iter().all(|(decl, found)| decl == found));
    }
}

/// One move: `from`, `to`, the members of `from` that stay, the declarations
/// before the moved ones, those, and what follows. There, and in `moved`,
/// `$` is the namespace they are in.
struct Move<'a> {
    from: &'a str,
    to: &'a str,
    stays: &'a [&'a str],
    world: &'a str,
    moved: &'a str,
    tail: &'a str,
}

/// Selected: all members of `legacy`, which move into `acme`.
fn moves<'a>(world: &'a str, moved: &'a str, tail: &'a str) -> Move<'a> {
    Move { from: "legacy", to: "acme", stays: &[], world, moved, tail }
}

impl Move<'_> {
    fn text(&self, ns: &str) -> String {
        let [moved, tail] = [self.moved, self.tail].map(|text| text.replace('$', ns));
        format!("{}\nnamespace {ns} {{ {moved} }}\n{tail}\n", self.world)
    }

    /// The answer, and whether the edited text still compiles.
    fn ask(&self, test: &str) -> (Option<String>, bool) {
        let dir = scratch(test);
        let path = dir.join("test.cpp");
        let (from, to): (Vec<_>, Vec<_>) =
            (self.from.split("::").collect(), self.to.split("::").collect());
        let ask = |compat| {
            let before = self.text(self.from);
            let (answer, clean) = front_end(&path, &before, compat, |fe| {
                let ast = fe.ast;
                let ids: Vec<_> = ast
                    .decls
                    .ids()
                    .filter(|&d| ast.decls.get(d).kind() != DeclKind::UsingShadow)
                    .filter(|&d| {
                        ast.semantic_parent(d).is_some_and(|parent| {
                            ast.decls.get(parent).kind() == DeclKind::Namespace
                                && name(ast, parent) == self.from
                        })
                    })
                    .filter(|&d| !self.stays.iter().any(|s| name(ast, d).ends_with(s)))
                    .collect();
                let rename = NamespaceRename { from: &from, to: &to };
                answer(fe, DeclIdentityMove::new(ast, fe.sm, rename, &ids, &[]).map(|_| ()))
            });
            assert!(clean, "{before}");
            answer.unwrap()
        };
        let answers = [19, 22].map(ask);
        assert_eq!(answers[0], answers[1]);
        let [answer, _] = answers;
        (answer, compiles(&path, &self.text(self.to)))
    }
}

fn collision(existing: &str) -> String {
    format!("collision {existing}")
}

// The namespace, class or enumeration that the using-declaration names is
// not found from the destination any more, or another one is.
#[test]
fn a_first_name_that_the_destination_does_not_find_is_a_collision() {
    let detail = "namespace legacy { namespace detail { constexpr int f(int) { return 1; } } }";
    let has = "namespace acme { using legacy::detail::f; }";
    let long = "namespace detail { constexpr int f(long) { return 2; } }";
    let f = "using detail::f;";
    for (world, moved, tail, stays, existing) in [
        (
            format!("{detail}\n{has}"),
            f,
            "static_assert($::f(1) == 1);",
            "detail",
            "legacy::detail::f",
        ),
        (
            format!("{long}\n{detail}\n{has}"),
            f,
            "static_assert(acme::f(1l) == 1);",
            "detail",
            "legacy::detail::f",
        ),
        (
            "namespace legacy { struct S { enum { A = 1 }; }; }
namespace acme { using legacy::S::A; }"
                .into(),
            "using S::A;",
            "",
            "S",
            "legacy::S::A",
        ),
        (
            "namespace legacy { namespace detail { enum class E { A = 1 }; } }
namespace acme { using legacy::detail::E; using enum E; }"
                .into(),
            "using enum detail::E;",
            "",
            "detail",
            "legacy::detail::E",
        ),
    ] {
        let form = Move { stays: &[stays], ..moves(&world, moved, tail) };
        assert_eq!(form.ask("first-name-stays"), (Some(collision(existing)), false), "{world}");
    }
    // Beside the source namespace, not beside the destination.
    let form = Move {
        from: "a::legacy",
        to: "b::acme",
        ..moves(
            "namespace a { namespace sib { constexpr int f(int) { return 1; } } }
namespace sib { constexpr int f(int) { return 2; } }
namespace b { namespace acme { using a::sib::f; } }",
            "using sib::f;",
            "static_assert($::f(1) == 1);",
        )
    };
    assert_eq!(form.ask("first-name-beside"), (Some(collision("a::sib::f")), false));
    // The destination does not have the function, and another namespace of
    // the name is around both.
    let world = format!(
        "namespace detail {{ constexpr int f(int) {{ return 2; }} }}\n{detail}\nnamespace acme {{}}"
    );
    let form = Move { stays: &["detail"], ..moves(&world, f, "static_assert($::f(1) == 1);") };
    assert_eq!(form.ask("first-name-around"), (Some(collision("detail")), false));
}

const THIRD: &str = "namespace third { constexpr int f(int) { return 1; } }";

// [basic.lookup.unqual]/2: the search ends at the innermost namespace that
// has the name. A using-directive brings it to a namespace around the
// nominated one, not to its own.
#[test]
fn the_first_name_is_looked_up_from_the_innermost_namespace_on() {
    let two = "namespace third { constexpr int f(int) { return 2; } }";
    let around = format!("{THIRD}\nnamespace o {{ {two} namespace acme {{ using ::third::f; }} }}");
    let root = format!(
        "namespace root {{ {THIRD} }}
namespace o {{ {two} namespace acme {{ using namespace ::root; using ::root::third::f; }} }}"
    );
    for (from, world, existing) in
        [("legacy", &around, "third::f"), ("root::legacy", &root, "root::third::f")]
    {
        let form = Move {
            from,
            to: "o::acme",
            ..moves(world, "using third::f;", "static_assert($::f(1) == 1);")
        };
        assert_eq!(form.ask("first-name-innermost"), (Some(collision(existing)), false), "{world}");
    }
    let directive = format!(
        "{THIRD}\nnamespace q {{ {two} }}\nnamespace acme {{ using ::third::f; using namespace q; }}"
    );
    let form = moves(&directive, "using third::f;", "");
    assert_eq!(form.ask("first-name-directive"), (Some(collision("third::f")), false));
    // Refused although the edited text means the same: where a
    // using-directive stands is not known.
    let common = format!(
        "namespace root {{ {THIRD} }}\nusing namespace root;\nnamespace acme {{ using root::third::f; }}"
    );
    let form = moves(&common, "using third::f;", "static_assert($::f(1) == 1);");
    assert_eq!(form.ask("first-name-directive"), (Some(collision("root::third::f")), true));
    // The same where main accepted: the directive stands after the moved one.
    let world = format!("{THIRD}\nnamespace q {{ {two} }}");
    let tail = "namespace acme { using namespace q; }\nstatic_assert($::f(1) == 1);";
    let form = moves(&world, "using third::f;", tail);
    assert_eq!(form.ask("first-name-directive"), (Some(collision("q::third")), true));
}

// The destination has the class under its own name, and that is the same.
#[test]
fn a_first_name_that_finds_the_same_entity_is_accepted() {
    let s = "struct S { enum { A = 1 }; };";
    let t = "template <class T> struct S { enum { A = 1 }; };";
    let e = "enum class E { A = 1 };";
    let forms = [
        form(
            &format!("{s}\nnamespace acme {{ using ::S; }}"),
            "using S::A;",
            "static_assert(legacy::A == 1);",
            Plan::Ok,
            Edited::All,
        ),
        form(
            &format!("{s}\nnamespace acme {{ using ::S; using ::S::A; }}"),
            "using S::A;",
            "",
            Plan::Ok,
            Edited::All,
        ),
        form(
            &format!("{t}\nnamespace acme {{ using ::S; }}"),
            "using S<int>::A;",
            "",
            Plan::Ok,
            Edited::All,
        ),
        form(
            &format!("{e}\nnamespace acme {{ using ::E; using enum ::E; }}"),
            "using enum E;",
            "",
            Plan::Ok,
            Edited::All,
        ),
        // A later namespace of the name is not seen.
        form(
            &format!("{THIRD}\nnamespace acme {{ using third::f; }}"),
            "using third::f;",
            "namespace acme { namespace third {} }",
            Plan::Ok,
            Edited::All,
        ),
        // Nothing is looked up before `::`.
        form(
            &format!("{THIRD}\nnamespace acme {{ using ::third::f; namespace third {{}} }}"),
            "using ::third::f;",
            "",
            Plan::Ok,
            Edited::All,
        ),
        // What moves along.
        form(
            "",
            "namespace third { constexpr int f(int) { return 1; } }\nusing third::f;",
            "static_assert(legacy::f(1) == 1);",
            Plan::Ok,
            Edited::All,
        ),
        // The alias of the enumeration, not the enumeration.
        form(
            "enum class E { A = 1 };\nusing D = E;\nnamespace acme { enum class E { B = 2 }; }",
            "using enum D;",
            "static_assert(int(legacy::A) == 1);",
            Plan::Collision("acme::E"),
            Edited::All,
        ),
    ];
    check(&forms, "first-name-same");
    let world = "enum class E { A = 1 };\nusing D = E;
namespace o { enum class E { A = 2 }; namespace acme {} }";
    let form =
        Move { to: "o::acme", ..moves(world, "using enum D;", "static_assert(int($::A) == 1);") };
    assert_eq!(form.ask("first-name-same-typedef"), (None, true));
}

// A using-declaration in a moved namespace is looked up from there too.
#[test]
fn a_using_declaration_in_a_moved_namespace_is_checked() {
    let third = format!(
        "{THIRD}\nnamespace acme {{ namespace third {{ constexpr int f(int) {{ return 2; }} }} }}"
    );
    let e = "enum class E { A = 1 };\nnamespace acme { enum class E { A = 2 }; }";
    for (world, moved, tail, existing) in [
        (
            third.as_str(),
            "namespace in { using third::f; }",
            "static_assert($::in::f(1) == 1);",
            "acme::third",
        ),
        (e, "namespace in { using enum E; }", "static_assert(int($::in::A) == 1);", "acme::E"),
    ] {
        assert_eq!(
            moves(world, moved, tail).ask("first-name-nested"),
            (Some(collision(existing)), false)
        );
    }
    let form = moves(THIRD, "namespace in { using third::f; }", "static_assert($::in::f(1) == 1);");
    assert_eq!(form.ask("first-name-nested"), (None, true));
}

// Positions do not order two declarations of one macro expansion.
#[test]
fn a_member_that_is_not_known_to_be_earlier_is_a_collision() {
    let world = "constexpr int x(int) { return 2; }
namespace other { constexpr int x(int) { return 1; } }
#define BOTH(ns) namespace ns { using other::x; } \\
  namespace acme { constexpr int g() { return x(1); } using other::x; }";
    let tail = "BOTH($)\nstatic_assert(acme::g() == 2);";
    let form = moves(world, "", tail);
    assert_eq!(form.ask("first-name-macro"), (Some(collision("other::x")), false));
    // The same for the first name.
    let world = format!(
        "#define THIRD(ns) {THIRD} namespace acme {{ using ::third::f; }} \\
  namespace ns {{ using third::f; }}"
    );
    let form = moves(&world, "", "THIRD($)\nstatic_assert(acme::f(1) == 1);");
    assert_eq!(form.ask("first-name-macro"), (Some(collision("third::f")), true));
}

// A variable is nearer than the enumeration. clang looks only for types
// there, GCC and kiln do not.
#[test]
fn anything_nearer_than_an_unqualified_enumeration_is_a_collision() {
    for (to, world) in [
        ("acme", "enum class E { A = 1 };\nnamespace acme { using enum ::E; inline int E = 3; }"),
        (
            "o::acme",
            "enum class E { A = 1 };
namespace o { inline int E = 3; namespace acme { using enum ::E; } }",
        ),
    ] {
        let form = moves(world, "using enum E;", "");
        let dir = scratch("first-name-nearer");
        let path = dir.join("test.cpp");
        let rename = to.split("::").collect::<Vec<_>>();
        for compat in [19, 22] {
            let (answer, clean) = front_end(&path, &form.text("legacy"), compat, |fe| {
                let rename = NamespaceRename { from: &["legacy"], to: &rename };
                let plan = DeclIdentityMove::new(fe.ast, fe.sm, rename, &selection(fe.ast), &[]);
                answer(fe, plan.map(|_| ()))
            });
            assert!(clean);
            assert_eq!(
                answer.unwrap(),
                Some(collision(&format!("{}::E", to.trim_end_matches("::acme"))))
            );
        }
    }
}

// A qualifier with more than identifiers and `::` names more than its first
// name: the answer is the one without a look at the text.
#[test]
fn a_qualifier_with_template_arguments_does_not_excuse_a_collision() {
    let body = "enum { A = I }; enum class E { B = I };";
    let s = format!(
        "constexpr int N = 1;\ntemplate <int I> struct S {{ {body} }};
namespace third {{ template <int I> struct S {{ {body} }}; }}"
    );
    let later = "third::S::A";
    let enumeration = "using enum third::S<1>::E; using E = third::S<1>::E;";
    for (macros, has, moved, existing) in [
        ("", "using ::S<1>::A;", "using S<N>::A;", "S::A"),
        ("", "using third::S<1>::A;", "using third::S<N>::A;", later),
        ("", "using third::S<1>::A;", "using ::third::S<N>::A;", later),
        ("", "using third::S<1>::A;", "using ::S, third::S<N>::A;", later),
        ("", enumeration, "using enum third::S<N>::E;", "acme::E"),
        // The arguments come from a macro, or the whole declaration does.
        ("#define S S<N>", "using third::S<1>::A;", "using third::S::A;", later),
        ("#define Q S<N>", "using third::S<1>::A;", "using third::Q::A;", later),
        ("#define Q <N>", "using third::S<1>::A;", "using third::S Q::A;", later),
        ("#define U using third::S<N>::A;", "using third::S<1>::A;", "U", later),
    ] {
        let test = if moved.contains("enum") {
            "static_assert(int($::B) == 1);"
        } else {
            "static_assert(int($::A) == 1);"
        };
        // Limit: refused as well where the destination has no other `N`.
        for (n, right) in [("constexpr int N = 5;", false), ("", true)] {
            let world = format!("{s}\nnamespace acme {{ {has} {n} }}\n{macros}");
            let form = moves(&world, moved, test);
            let answer = (Some(collision(existing)), right);
            assert_eq!(form.ask("qualifier-arguments"), answer, "{}", form.text(form.from));
        }
    }
}

#[test]
fn a_qualifier_with_decltype_does_not_excuse_a_collision() {
    let s = "struct K { enum { A = 1 }; };\nstruct K2 { enum { A = 2 }; };\nconstexpr K k{};
namespace acme { using ::K::A; constexpr K2 k{}; }";
    for (macros, moved) in [
        ("", "using decltype(k)::A;"),
        ("#define K decltype(k)", "using K::A;"),
        // What seems to be the declaration is in a comment.
        ("", "using decltype(k) // using K\n::A;"),
        ("", "using decltype(k) // K,\n::A;"),
        ("", "using decltype(k) // \\\n using K\n::A;"),
    ] {
        let world = format!("{s}\n{macros}");
        let form = moves(&world, moved, "static_assert(int($::A) == 1);");
        let answer = (Some(collision("K::A")), false);
        assert_eq!(form.ask("qualifier-decltype"), answer, "{}", form.text(form.from));
    }
}

// A splice is stored as what it designates. That name is not in the text: the
// destination can have another reflection, and what has the name is no matter.
#[test]
fn a_qualifier_with_a_splice_is_not_read() {
    let third = "namespace third { constexpr int f(int) { return 1; } struct S { enum { A = 1 }; };
enum class E { B = 1 }; }
namespace fourth { constexpr int f(int) { return 2; } struct S { enum { A = 2 }; };
enum class E { B = 2 }; }";
    let f = "static_assert($::f(1) == 1);";
    let a = "static_assert(int($::A) == 1);";
    let b = "static_assert(int($::B) == 1);";
    for (r, has, moved, test, existing) in [
        ("third", "using third::f;", "using [: R :]::f;", f, "third::f"),
        ("third", "using third::S::A;", "using [: R :]::S::A;", a, "third::S::A"),
        ("third::S", "using third::S::A;", "using [: R :]::A;", a, "third::S::A"),
        ("third::E", "using third::E::B;", "using [: R :]::B;", b, "third::E::B"),
        (
            "third::E",
            "using enum third::E; using E = third::E;",
            "using enum [: R :];",
            b,
            "acme::E",
        ),
        (
            "third",
            "using enum third::E; using E = third::E;",
            "using enum [: R :]::E;",
            b,
            "acme::E",
        ),
    ] {
        let world = format!("{third}\nconstexpr auto R = ^^{r};");
        let fourth = r.replace("third", "fourth");
        for (r, right) in
            [(format!("constexpr auto R = ^^{fourth};"), false), (String::new(), true)]
        {
            let world = format!("{world}\nnamespace acme {{ {has} {r} }}");
            let form = moves(&world, moved, test);
            let answer = (Some(collision(existing)), right);
            assert_eq!(form.ask("qualifier-splice"), answer, "{}", form.text(form.from));
        }
        // Another entity with the name of the designated one.
        let world = format!("{world}\nnamespace acme {{ namespace third {{}} struct S; }}");
        let form = moves(&world, moved, test);
        assert_eq!(form.ask("qualifier-splice"), (None, true), "{}", form.text(form.from));
    }
}

// A using-directive of the destination brings a name to the namespace around
// the nominated one, so what is nearer to the destination hides it.
#[test]
fn a_directive_of_the_destination_does_not_hide_a_nearer_name() {
    let world = format!(
        "namespace q {{ namespace third {{ constexpr int f(int) {{ return 2; }} }} }}
namespace o {{ {THIRD} namespace acme {{ using namespace ::q; }} }}"
    );
    let form = Move {
        from: "o::legacy",
        to: "o::acme",
        ..moves(&world, "using third::f;", "static_assert($::f(1) == 1);")
    };
    assert_eq!(form.ask("first-name-nearer-directive"), (None, true));
}

// `legacy::acme` moves too: its `third` is not around the using-declaration.
#[test]
fn a_member_that_leaves_the_destination_is_not_found() {
    let dir = scratch("first-name-leaves");
    let path = dir.join("test.cpp");
    let inner = "namespace acme { namespace third { constexpr int f(int) { return 2; } } }";
    let text = |open: &str, close: &str| {
        format!("{THIRD}\nnamespace legacy {{ {open} {inner} using third::f; {close} }}")
    };
    let before = format!("{}\nstatic_assert(legacy::f(1) == 1);", text("", ""));
    let rename = NamespaceRename { from: &["legacy"], to: &["legacy", "acme"] };
    for compat in [19, 22] {
        let (refused, clean) = front_end(&path, &before, compat, |fe| {
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, rename, &selection(fe.ast), &[]);
            answer(fe, plan.map(|_| ()))
        });
        assert!(clean);
        assert_eq!(refused.unwrap(), None);
    }
    let after =
        format!("{}\nstatic_assert(legacy::acme::f(1) == 1);", text("namespace acme {", "}"));
    assert!(compiles(&path, &after));
}

// Whether `detail` moves is not known in a source namespace that is nested
// too deeply. It stays, and the edited text names the global one.
#[test]
fn a_first_name_of_unknown_placement_does_not_excuse_a_collision() {
    let from = (0..60).map(|i| format!("n{i}")).collect::<Vec<_>>().join("::");
    let detail = |n: i32| format!("namespace detail {{ constexpr int f(int) {{ return {n}; }} }}");
    let world = format!(
        "namespace {from} {{ {} }}\n{}\nnamespace acme {{ using {from}::detail::f; }}",
        detail(1),
        detail(2)
    );
    let form = Move {
        from: &from,
        stays: &["detail"],
        ..moves(&world, "using detail::f;", "static_assert($::f(1) == 1);")
    };
    let expected = collision(&format!("{from}::detail::f"));
    assert_eq!(form.ask("first-name-deep"), (Some(expected), false));
}

// A limit: a using-declaration that a macro writes is not read, and its first
// name is not looked up. Here the macro declares that name for the destination
// before the using-declaration, and the edited text does not hold.
#[test]
fn a_first_name_that_a_macro_writes_is_not_looked_up() {
    for (world, using, later, test) in [
        (
            "namespace third { constexpr int f(int) { return N; } }",
            "using third::f;",
            "namespace third {}",
            "static_assert($::f(1) == 1);",
        ),
        ("struct S { enum { A = N }; };", "using S::A;", "struct S;", "static_assert($::A == 1);"),
    ] {
        let [one, two] = ["1", "2"].map(|n| world.replace('N', n));
        let world = format!(
            "{one}\n#define BOTH(ns) namespace acme {{ {two} }} namespace ns {{ {using} }}"
        );
        let tail = format!("BOTH($)\nnamespace acme {{ {later} }}\n{test}");
        assert_eq!(moves(&world, "", &tail).ask("first-name-again"), (None, false));
    }
}

// The destination gets the name `S` only after the using-declaration, in one
// macro expansion with it: the edited text names the global class.
#[test]
fn a_first_name_of_unknown_order_does_not_excuse_a_collision() {
    let world = "namespace root { struct S { enum { A = 1 }; }; }\nstruct S { enum { A = 2 }; };
namespace acme { using root::S::A; }
#define BOTH(ns) namespace ns { using S::A; } namespace acme { using root::S; }";
    let tail = "BOTH($)\nstatic_assert($::A == 1);";
    let form = Move { from: "root::legacy", ..moves(world, "", tail) };
    assert_eq!(form.ask("first-name-order"), (Some(collision("root::S::A")), false));
}

// The name at a `using enum` is read from the text, where the name of a
// typedef stands and not that of the enumeration. What a macro writes and a
// name with a line splice are not read.
#[test]
fn the_name_at_a_using_enum_that_a_macro_writes_is_not_looked_up() {
    let e = "enum class E { A = 1 };\nusing D = E;";
    let test = "static_assert(int($::A) == 1);";
    // In a macro, or in the argument of one. A limit: the edited text names
    // the enumeration of the destination.
    let other = "namespace acme { enum class D { A = 2 }; }";
    for (define, moved) in
        [("#define U using enum D;", "U"), ("#define U(x) using enum x;", "U(D)")]
    {
        let world = format!("{e}\n{other}\n{define}");
        let form = moves(&world, moved, test);
        assert_eq!(form.ask("enumeration-macro"), (None, false), "{define}");
    }
    // A limit: the edited text still means the same.
    let world = "enum class E { A = 1 };\nnamespace acme { using ::E; using enum E; }
#define U using enum E;";
    assert_eq!(moves(world, "U", test).ask("enumeration-macro"), (Some(collision("E")), true));
    // `Dx`, not `D`.
    let world = "enum class E { A = 1 };\nusing Dx = E;\nstruct D {};
namespace acme { struct D {}; }";
    assert_eq!(moves(world, "using enum D\\\nx;", test).ask("enumeration-splice"), (None, true));
}

// Two typedefs of one enumeration, both found: neither is the one named.
#[test]
fn an_enumeration_that_two_declarations_name_is_not_compared() {
    let world =
        "enum class E { A = 1 };\nnamespace p { using D = E; }\nnamespace q { using D = E; }
using namespace p;\nusing namespace q;";
    let form = moves(world, "using enum D;", "static_assert(int($::A) == 1);");
    assert_eq!(form.ask("enumeration-two"), (None, true));
}

// An unscoped enumerator is a member of the namespace of its enumeration, and
// of those of which that is an inline namespace.
#[test]
fn an_unscoped_enumerator_is_a_member_of_its_namespace() {
    let ambiguous = "enum class E { A = 1 };\nnamespace acme {
inline namespace v1 { enum X { A = 2 }; } inline namespace v2 { enum Y { A = 3 }; } }";
    let form = moves(ambiguous, "using enum E;", "static_assert(int($::A) == 1);");
    assert_eq!(form.ask("enumerator-ambiguous"), (Some("ambiguous".into()), false));
    // Through another using-declaration: `found_key` would change.
    let own = "namespace acme { enum E { A = 1 }; }\nnamespace w { using acme::A; }";
    let form = moves(own, "using w::A;", "static_assert($::A == 1);");
    assert_eq!(form.ask("enumerator-own"), (Some(collision("acme::E::A")), true));
}

// Limits: each answer is `Ok`, and the edited text means something else.
#[test]
fn known_wrong_answers_of_a_moved_using_declaration() {
    let class = "namespace third { struct B { constexpr int f(int) const { return 1; } }; }
namespace acme { namespace third { struct B { constexpr int f(int) const { return 2; } }; } }";
    let arguments = "constexpr int N = 1;\ntemplate <int I> struct S { enum E { A = I }; };
namespace acme { constexpr int N = 5; }";
    for form in [
        // A using-declaration in a moved class.
        moves(
            class,
            "struct D : third::B { using third::B::f; constexpr int f(char) const { return 3; } };",
            "static_assert($::D{}.f(1) == 1);",
        ),
        // Template arguments, and nothing under the name at the destination.
        moves(arguments, "using S<N>::A;", "static_assert(int($::A) == 1);"),
        // The first name is lost, and the destination has nothing under the
        // name.
        Move {
            stays: &["detail"],
            ..moves(
                "namespace legacy { namespace detail { constexpr int f(int) { return 1; } } }",
                "using detail::f;",
                "",
            )
        },
        // The destination has the enumerators later, or only one of them.
        moves(
            "namespace q { enum class E { A = 4 }; }\nconstexpr int A = 6;",
            "using enum q::E;",
            "namespace acme { constexpr int g() { return int(A); } }
namespace acme { using enum q::E; }\nstatic_assert(acme::g() == 6);",
        ),
        moves(
            "namespace q { enum class E { A = 4, B = 5 }; }\nconstexpr int B = 6;
namespace acme { using q::E::A; }",
            "using enum q::E;",
            "namespace acme { constexpr int g() { return int(B); } }
static_assert(acme::g() == 6);",
        ),
        // WP-6684: a function, not a using-declaration.
        moves(
            "namespace acme { constexpr int h(long) { return 6; } }",
            "constexpr int h(int) { return 1; }",
            "static_assert($::h(1l) == 1);",
        ),
    ] {
        assert_eq!(form.ask("first-name-limits"), (None, false), "{}", form.text(form.from));
    }
}

// Limit (WP-6683): a collision, and the edited text means the same.
#[test]
fn a_header_between_two_overloads_of_the_destination_is_a_collision() {
    let form = moves(
        "namespace acme { template <class T> constexpr int isa(const T &) { return 1; } }",
        "using acme::isa;",
        "namespace acme { template <class T> constexpr int isa(const T *) { return 2; } }
static_assert($::isa(1) == 1);",
    );
    assert_eq!(form.ask("first-name-overloads"), (Some(collision("acme::isa")), true));
}

// A later declaration of the same entity changes nothing.
#[test]
fn a_target_that_is_declared_again_is_accepted() {
    let forms = [
        form(
            "namespace p { typedef int T; }\nnamespace acme { using p::T; }",
            "using p::T;",
            "namespace p { typedef int T; }\nstatic_assert(sizeof(legacy::T) == 4);",
            Plan::Ok,
            Edited::All,
        ),
        form(
            "namespace p { constexpr int x(int); }\nnamespace acme { using p::x; }",
            "using p::x;",
            "namespace p { constexpr int x(int) { return 1; } }\nstatic_assert(legacy::x(1) == 1);",
            Plan::Ok,
            Edited::All,
        ),
    ];
    check(&forms, "using-targets-again");
}
