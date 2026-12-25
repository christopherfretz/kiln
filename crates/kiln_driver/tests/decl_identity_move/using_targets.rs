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

fn front_end<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> (Option<T>, bool) {
    std::fs::write(path, text).unwrap();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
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
fn refusal(path: &Path, text: &str, compat: u8) -> Option<String> {
    let (answer, clean) = front_end(path, text, compat, |fe| {
        let ast = fe.ast;
        let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &selection(ast), &[]);
        plan.err().map(|e| match e {
            DeclIdentityMoveError::DestinationCollision { existing, .. } => {
                format!("collision {}", name(ast, existing))
            }
            DeclIdentityMoveError::DestinationAmbiguous { .. } => String::from("ambiguous"),
            e => format!("{e:?}"),
        })
    });
    assert!(clean, "{text}");
    answer.unwrap()
}

fn compiles(path: &Path, text: &str) -> bool {
    let clean = [19, 22].map(|compat| front_end(path, text, compat, |_| ()).1);
    for compiler in compilers() {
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

    // The same entity. The edited text's shadow has another qualifier.
    let dir = scratch("using-targets-qualifier-same");
    let path = dir.join("test.cpp");
    let alias = "namespace third = ::third;";
    for (same, using) in [
        (alias, "using third::f;"),
        ("namespace third { using ::third::f; }", "using third::f;"),
        // The alias is only the first component.
        (alias, "using third::x::f;"),
    ] {
        let x = format!("namespace third::x {{ {} }}", f(1));
        let world = format!("{third}\n{x}\nnamespace acme {{ {same} }}");
        let f = form(&world, using, test, Ok, All);
        assert_eq!([19, 22].map(|compat| refusal(&path, &before(&f), compat)), [None, None]);
        assert!(compiles(&path, &after(&f)));
    }

    // Limit, a wrong `Ok` (WP-6679): a `using enum` declaration does not
    // record that an alias named the enumeration. The edited text names
    // another one.
    let world = "enum class E { A = 1 };\ntypedef E D;
namespace acme { enum class F { A = 2 }; typedef F D; }";
    let f = form(world, "using enum D;", "static_assert(int(legacy::A) == 1);", Ok, Nobody);
    assert_eq!([19, 22].map(|compat| refusal(&path, &before(&f), compat)), [None, None]);
    assert!(!compiles(&path, &after(&f)));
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
        form(typedefs, "using D::A;", test, Collision("acme::F"), Nobody),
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

// What a module declares is there before the using-declaration.
#[test]
fn an_imported_name_captures_the_qualifier() {
    let dir = scratch("using-targets-qualifier-module");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    let nested = "namespace acme { namespace third { constexpr int f(int) { return 2; } } }";
    write("m.cppm", &format!("export module m;\nexport extern \"C++\" {{ {nested} }}"));
    let world = "import m;\nnamespace third { constexpr int f(int) { return 1; } }";
    write("use.cpp", &format!("{world}\nnamespace legacy {{ using third::f; }}"));
    for compat in [19, 22] {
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
            let Err(DeclIdentityMoveError::DestinationCollision { existing, .. }) = plan else {
                panic!("{:?}", plan.err());
            };
            assert_eq!(name(ast, existing), "acme::third");
            assert_ne!(ast.modules.owner(existing).unit, 0);
        });
        assert_eq!(report.unwrap().errors, 0);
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
