//! Written namespace declarations that cross a namespace edit (WP-5341).
use super::{DeclIdentityMove, FrontEnd, RENAME, decl_identity_key, lookup, parse, plain, scratch};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::names::DeclNameKind;
use std::collections::BTreeSet;

const TAGS: &str = "
typedef enum { good, bad } Result;
typedef enum { strict, lenient } Flags, SecondName;
Result convert(const char*, Flags);
Result convert(const char*, Result);
extern Flags default_flag;
typedef struct { int read() const; } Reader;
using Writer = struct { int field; };
enum { First, Last };
enum : unsigned { Start = 1 };
enum { other } original;
typedef decltype(original) Later;
void read_later(Later);
";

const MODELS: &str = "
namespace traits {
template<class T> inline constexpr bool is_pointer_v = false;
template<class T> inline constexpr bool is_signed_v = true;
template<bool, class T = void> struct enable_if { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class T> struct iterator_traits { using category = T; };
template<class T> struct random_access { static constexpr bool value = true; };
template<class T> T&& declval();
template<class T> T begin(T&);
template<class T> T&& forward(T&);
template<class... Ts> int make_tuple(Ts...);
template<class T> int adapt(T);
}
";

const TEMPLATES: &str = "
template<class T> struct Save {};
template<class T> Save(T&) -> Save<T>;
template<class T> Save(T&, const T&) -> Save<T>;
template<class T> Save(T&, T&&) -> Save<T>;
template<class T> struct Apply {};
template<unsigned N> struct Apply<char[N]> {};
template<unsigned N> struct Apply<const char[N]> {};
template<class T, unsigned N> struct Apply<T[N]> {};
template<class T, class = void> struct Pointer {};
template<class T> struct Pointer<T, traits::enable_if_t<traits::is_pointer_v<T>>> {};
template<class T, class = void> struct Sized {};
template<class T> struct Sized<T, decltype((sizeof(Pointer<T>) + sizeof(T)), void())> {};
template<class T> traits::enable_if_t<traits::is_signed_v<T>, T> add(T, T, T&);
template<class R> auto size(R&& range,
  traits::enable_if_t<traits::random_access<
    typename traits::iterator_traits<decltype(range.begin())>::category>::value>* = nullptr)
  { return 0; }
template<class T> using Element = decltype(*traits::begin(traits::declval<T&>()));
template<class T, unsigned N = 0> struct Vector {};
template<class R> Vector<Element<R>> to_vector(R&&);
template<unsigned N, class R> Vector<Element<R>, N> to_vector(R&&);
template<class... T> auto format(const char*, T&&... args)
  -> Vector<decltype(traits::make_tuple(traits::adapt(traits::forward<T>(args))...))>;
";

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    keys: Vec<Box<[u8]>>,
    guides: usize,
    partials: usize,
}

fn snapshot(fe: &FrontEnd<'_, '_>, scope: &str, moving: bool) -> Snapshot {
    let ast = fe.ast;
    let ns = lookup(ast, ast.tu, scope);
    let plan = moving.then(|| DeclIdentityMove::new(ast, fe.sm, RENAME, &[ns], &[]).unwrap());
    let mut out = Snapshot { keys: Vec::new(), guides: 0, partials: 0 };
    for d in ast.members(ns) {
        let node = ast.decls.get(d);
        if node.has(DeclFlags::IMPLICIT) || node.kind() == DeclKind::Empty {
            continue;
        }
        let rename = moving.then_some(RENAME);
        let k = decl_identity_key(ast, fe.sm, d, rename).unwrap_or_else(|| {
            panic!(
                "unkeyed {:?} {:?} at {:?}",
                node.kind(),
                ast.names.simple_spelling(node.name(), ast.symbols()),
                fe.sm.offset_of(node.loc())
            )
        });
        if let Some(plan) = &plan {
            assert_eq!(k, plan.declaration_key(d).unwrap());
        }
        out.guides += usize::from(node.name().kind() == DeclNameKind::DeductionGuide);
        out.partials += usize::from(ast.partial_spec_info(d).is_some());
        out.keys.push(k);
    }
    assert_eq!(out.keys.iter().collect::<BTreeSet<_>>().len(), out.keys.len());
    out
}

fn stable(body: &str, label: &str) -> Snapshot {
    let dir = scratch(label);
    let path = dir.join("unit.cpp");
    let mut result = None;
    for compat in [19, 22] {
        let pre = format!("{MODELS}namespace legacy {{ {body} }}");
        let edit = format!("namespace unrelated {{ struct S; }}\n{pre}");
        let post = format!("{MODELS}namespace acme {{ {body} }}");
        let before = || parse(&path, &pre, compat, |fe| snapshot(fe, "legacy", false));
        let unchanged = before();
        assert_eq!(before(), unchanged);
        assert_eq!(parse(&path, &edit, compat, |fe| snapshot(fe, "legacy", false)), unchanged);
        let renamed = parse(&path, &pre, compat, |fe| snapshot(fe, "legacy", true));
        assert_ne!(renamed.keys, unchanged.keys);
        assert_eq!(parse(&path, &post, compat, |fe| snapshot(fe, "acme", false)), renamed);
        result = Some(unchanged);
    }
    result.unwrap()
}

/// [dcl.typedef]/9 and [dcl.enum] supply distinct names for linkage.
#[test]
fn linked_tags_and_first_enumerators_survive_edits() {
    stable(TAGS, "wp5341-tags");
}

#[test]
fn written_templates_partials_and_guides_survive_edits() {
    let summary = stable(TEMPLATES, "wp5341-templates");
    assert_eq!(summary.guides, 3);
    assert_eq!(summary.partials, 5);
}

/// [dcl.typedef]/9 binds the alias and the unnamed tag for linkage.
#[test]
fn linkage_typedef_and_tag_share_placement_but_keep_distinct_keys() {
    let dir = scratch("wp5341-linked-move");
    let path = dir.join("unit.cpp");
    let pre = r#"namespace legacy {
      typedef enum { value } Flag;
      extern "C" int consume(Flag);
      static void internal(Flag);
      int read(Flag);
    }"#;
    for compat in [19, 22] {
        parse(&path, pre, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let alias = lookup(ast, ns, "Flag");
            let tag = ast.types.as_enum(ast.decls.get(alias).ty().unwrap()).unwrap();
            let read = lookup(ast, ns, "read");
            let consume = lookup(ast, ns, "consume");
            let internal = lookup(ast, ns, "internal");
            assert_eq!(ast.decls.typedef_for_anon(tag), Some(alias));
            assert_ne!(plain(fe, tag), plain(fe, alias));
            assert!(decl_identity_key(ast, fe.sm, internal, None).is_none());
            for selected in [tag, alias] {
                let plan =
                    DeclIdentityMove::new(ast, fe.sm, RENAME, &[selected, read, consume], &[])
                        .unwrap();
                for d in [tag, alias, read] {
                    let after = plan.declaration_key(d).unwrap();
                    assert_ne!(after, plain(fe, d));
                    assert_eq!(after, decl_identity_key(ast, fe.sm, d, Some(RENAME)).unwrap());
                }
                assert_eq!(plan.declaration_key(consume).unwrap(), plain(fe, consume));
            }
        });
    }
}

/// The bytes here are the identity protocol as of 78a121d04. In particular,
/// absence of written template arguments on a `DeclRefExpr` adds no byte.
#[test]
fn existing_identity_bytes_are_unchanged() {
    use std::fmt::Write as _;
    let dir = scratch("identity-bytes");
    let path = dir.join("golden.cpp");
    for compat in [19, 22] {
        let actual = parse(&path, include_str!("golden.cpp"), compat, |fe| {
            let ast = fe.ast;
            let mut seen = std::collections::HashSet::new();
            let mut out = String::new();
            for d in ast.decls.ids() {
                let Some(ext) = ast.decl_extents.get(d) else { continue };
                let Some((file, _)) = fe.sm.offset_of(ext.name.lo) else { continue };
                if Some(file) != fe.main_file {
                    continue;
                }
                let key = ast.entity_key(ast.described_template(d).unwrap_or(d));
                if !seen.insert(key) {
                    continue;
                }
                let Some(bytes) = decl_identity_key(ast, fe.sm, key, None) else { continue };
                let name = fe.sm.span_text(ext.name).unwrap();
                write!(out, "{:?}\t{name}\t", ast.decls.get(key).kind()).unwrap();
                for b in &bytes {
                    write!(out, "{b:02x}").unwrap();
                }
                out.push('\n');
            }
            out
        });
        assert_eq!(actual, include_str!("golden.tsv"));
    }
}

/// [dcl.enum] and [dcl.typedef]/9 identify the type independently of
/// source order. Inserting a new enum must not join adjacent overloads.
#[test]
fn first_enumerator_prevents_wrong_joins() {
    let dir = scratch("wp5341-enum-insertion");
    let path = dir.join("unit.cpp");
    std::fs::write(dir.join("x.h"), "enum { x1 };\n").unwrap();
    for compat in [19, 22] {
        let keys = |outside: &str, prefix: &str| {
            let text = format!(
                "{outside}\nnamespace legacy {{\n{prefix}\nenum {{ a1 }};\nenum {{ b1 }};\n\
                 int f(decltype(a1));\nint f(decltype(b1));\n}}\n"
            );
            parse(&path, &text, compat, |fe| {
                let ns = lookup(fe.ast, fe.ast.tu, "legacy");
                let mut out = fe
                    .ast
                    .members(ns)
                    .filter(|&d| {
                        matches!(fe.ast.decls.get(d).kind(), DeclKind::Enum | DeclKind::Function)
                    })
                    .map(|d| plain(fe, d))
                    .collect::<Vec<_>>();
                assert!(out.len() >= 4);
                assert_eq!(out.iter().collect::<BTreeSet<_>>().len(), out.len());
                out.split_off(out.len() - 4)
            })
        };
        let baseline = keys("namespace other {}", "");
        assert_eq!(baseline, keys("namespace other {}", "enum { n1 };"));
        assert_eq!(baseline, keys("namespace other { enum { z1 }; }", ""));
        assert_eq!(keys("", "enum { x1 };"), keys("", "#include \"x.h\""));
    }
}

/// [dcl.typedef]/9 and [dcl.enum] supply no name for either type.
/// A signature using such a type must not acquire a positional key.
#[test]
fn anonymous_types_without_a_linkage_name_stay_unknown() {
    let dir = scratch("wp5341-no-linkage-name");
    for compat in [19, 22] {
        let text = "namespace legacy { enum {} e; struct {} r; void f(decltype(e)); void g(decltype(r)); }";
        parse(&dir.join("unit.cpp"), text, compat, |fe| {
            let ns = lookup(fe.ast, fe.ast.tu, "legacy");
            let mut count = 0;
            for d in fe.ast.members(ns) {
                let node = fe.ast.decls.get(d);
                if matches!(node.kind(), DeclKind::Enum | DeclKind::CXXRecord | DeclKind::Function)
                {
                    assert!(decl_identity_key(fe.ast, fe.sm, d, None).is_none(), "{d:?}");
                    count += 1;
                }
            }
            assert_eq!(count, 4);
        });
    }
}

/// [dcl.enum] names the type in the semantic scope of the enclosing
/// class. The typedef name still wins under [dcl.typedef]/9.
#[test]
fn class_enum_keys_reach_methods_and_external_signatures() {
    use std::fmt::Write as _;
    let dir = scratch("wp5341-class-enum");
    let path = dir.join("unit.cpp");
    let fixture = include_str!("class_enums.cpp");
    stable(fixture, "wp5341-class-enum-move");
    for compat in [19, 22] {
        for prefix in ["", "struct Unrelated { enum { s1 }; };\n"] {
            let actual = parse(&path, &format!("{prefix}{fixture}"), compat, |fe| {
                let ast = fe.ast;
                let mut out = String::new();
                let mut keys = BTreeSet::new();
                let s = lookup(ast, ast.tu, "S");
                let w = lookup(ast, ast.tu, "W");
                let t = lookup(ast, w, "T");
                let mut add = |label: &str, d| {
                    let k = decl_identity_key(ast, fe.sm, d, None)
                        .unwrap_or_else(|| panic!("missing {label} ({d:?})"));
                    write!(out, "{label}\t").unwrap();
                    for b in &k {
                        write!(out, "{b:02x}").unwrap();
                    }
                    out.push('\n');
                    assert!(keys.insert(k), "duplicate key for {label}");
                };
                for (label, scope, name) in
                    [("S::s1", s, "s1"), ("S::s2", s, "s2"), ("W::T::w1", t, "w1")]
                {
                    let enumerator = lookup(ast, scope, name);
                    let tag = ast.semantic_parent(enumerator).unwrap();
                    assert_eq!(ast.decls.get(tag).kind(), DeclKind::Enum);
                    add(&format!("enum {label}"), tag);
                    add(label, enumerator);
                }
                for (label, name) in [("TT<int>::tt1", "h3"), ("TT<long>::tt1", "h4")] {
                    let decl = lookup(ast, ast.tu, name);
                    let proto = ast.types.proto(ast.decls.get(decl).ty().unwrap()).unwrap();
                    let tag = ast.types.as_enum(ast.types.params(proto)[0]).unwrap();
                    add(&format!("enum {label}"), tag);
                    add(label, lookup(ast, ast.semantic_parent(tag).unwrap(), "tt1"));
                }
                for (label, scope, name) in [
                    ("S::SE", s, "SE"),
                    ("S::m", s, "m"),
                    ("S::m2", s, "m2"),
                    ("::h", ast.tu, "h"),
                    ("::h2", ast.tu, "h2"),
                    ("W::h", w, "h"),
                    ("::h3", ast.tu, "h3"),
                    ("::h4", ast.tu, "h4"),
                ] {
                    add(label, lookup(ast, scope, name));
                }
                out
            });
            assert_eq!(actual, include_str!("class_enums.tsv"));
        }
    }
}
