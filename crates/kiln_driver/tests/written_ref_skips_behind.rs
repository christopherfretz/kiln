//! What a key takes out of its account behind a failure it records
//! (spec/ast.md §18.14.15, "Behind a failure", WP-5745): the lookups that
//! need the operand that failed, and the parts behind a failure that ends
//! the substitution for every supported compiler. Everything else that kiln
//! finds left out counts, above all an operand beside the one that failed.
//! The forms in which it finds none are named there under "Known false certificates".
//!
//! The answers of the other compilers were taken with clang 19.1 and 22 and
//! g++ 13.3, 14.2 and 16.1, with a control program for each form whose
//! failure is mended: there the text behind it is a hard error.

#![forbid(unsafe_code)]

mod scratch;

use std::fs;
use std::process::Command;

use scratch::scratch;

/// `Trap<T>`, `hit(T())` and an operator or call with an `S<T>` are hard
/// errors (`TRAP`).
const COMMON: &str = "\
template <class T> struct Trap { static_assert(sizeof(T) == 0, \"TRAP\"); using type = int; };
namespace n {
template <class T> struct S {};
template <class T, class U> typename Trap<T>::type operator+(U &&, S<T>);
template <class T, class U> typename Trap<T>::type operator+(S<T>, U &&);
template <class T, class... U> typename Trap<T>::type h(S<T>, U &&...);
template <class T> typename Trap<T>::type hit(T);
struct M { int m; };
struct B {
  void f(int) = delete;
  using num = int;
  struct Open;
protected:
  B(int);
public:
  B();
};
M del(B) = delete;
int nofn(int);
int two(B, long);
int two(B, char);
}
using n::B; using n::S; using n::del; using n::nofn; using n::two;
template <class T> struct Box { template <class... U> Box(U &&...); };
int any(...);
";

struct Key {
    unaccounted: u32,
    /// Of these, what was selected without a token (`unaccounted-misses`).
    misses: u32,
    behind: u32,
    cert: bool,
    /// The text at each skipped place and its word.
    at: Vec<(String, String)>,
}

/// The key of `source` that starts with `name`; `None` when the program has
/// the hard error.
fn key(tag: &str, level: u32, source: &str, name: &str) -> Option<Key> {
    let dir = scratch(tag);
    fs::write(dir.join("u.cpp"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-std=c++20"])
        .args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .args([&format!("-fclang-compat={level}"), "u.cpp"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        assert!(err.contains("TRAP"), "{tag}: {err}\n{source}");
        return None;
    }
    let dump = String::from_utf8(out.stdout).unwrap();
    let start = format!("keys  key={name}");
    let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with(&start)).collect();
    let head: Vec<&&str> = lines.iter().filter(|l| l.contains(" rows=")).collect();
    assert_eq!(head.len(), 1, "{tag}: {name}: {dump}\n{source}");
    let word = |l: &str, w: &str| {
        l.rsplit_once(&format!(" {w}=")).map(|(_, v)| v.split(' ').next().unwrap().to_owned())
    };
    let text = |at: &str| {
        let mut p = at.rsplit(':');
        let col: usize = p.next().unwrap().parse().unwrap();
        let line: usize = p.next().unwrap().parse().unwrap();
        let rest = &source.lines().nth(line - 1).unwrap()[col - 1..];
        let name = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        rest[..name.max(1)].to_owned()
    };
    let mut at: Vec<(String, String)> = lines
        .iter()
        .filter_map(|l| Some((word(l, "skipped-at")?, word(l, "reason")?)))
        .map(|(at, w)| (text(&at), w))
        .collect();
    at.sort();
    Some(Key {
        unaccounted: word(head[0], "unaccounted").unwrap().parse().unwrap(),
        misses: lines
            .iter()
            .find_map(|l| word(l, "unaccounted-misses"))
            .map_or(0, |n| n.parse().unwrap()),
        behind: word(head[0], "behind-failure").map_or(0, |n| n.parse().unwrap()),
        cert: word(head[0], "cert").unwrap() == "1",
        at,
    })
}

const NEEDS: &str = "needs-failed-operand";

/// How an expression becomes a key: a trailing and a leading return type of a
/// deduction, a requirement of a concept.
const KINDS: [(&str, &str, &str); 3] = [
    (
        "deduce:q(",
        "template <class T> auto q(T *) -> decltype(",
        ");\nlong q(...);\nlong b = sizeof(q((B *)0));\n",
    ),
    (
        "deduce:q(",
        "template <class T> decltype(",
        ") q(int);\ntemplate <class> long q(...);\nlong b = sizeof(q<B>(0));\n",
    ),
    ("sat:K@", "template <class T> concept K = requires { ", "; };\nbool b = K<B>;\n"),
];

/// Every key of `form` with `FAIL` replaced, at both levels.
fn each(tag: &str, form: &str, fail: &str, mut look: impl FnMut(&str, Option<Key>)) {
    for (k, (name, before, after)) in KINDS.iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("behind-{tag}-{k}-{level}");
            let form = form.replace("FAIL", fail);
            let source = format!("{COMMON}{before}{form}{after}");
            let found = key(&tag, level, &source, name);
            look(&format!("{tag}: {form}"), found);
        }
    }
}

fn is_constraint(tag: &str) -> bool {
    tag.contains("-2-19:") || tag.contains("-2-22:")
}

/// The failures that end an expression: a missing name and a missing type, a
/// name nobody declares, no matching function, an ambiguous call, no such
/// operator, a deleted function. No compiler looks up the operator or the function around one,
/// except clang 19 and 22 around a call of a deleted function: that is a
/// limit of the certificate (spec/ast.md §18.14.15).
const FAILS: [&str; 8] = [
    "T::v",
    "typename T::type{}",
    "nothing(T())",
    "nofn(T())",
    "two(T(), 0)",
    "*T()",
    "del(T())",
    "T{}[1]",
];

/// An operator around the failure, at any depth.
#[test]
fn a_lookup_that_needs_the_failed_operand_does_not_count() {
    let forms = [
        ("FAIL + S<int>()", 1),
        ("(FAIL, 1) + S<int>()", 2),
        ("-(FAIL) + S<int>()", 2),
        ("S<T>() + (int)(FAIL)", 1),
        ("S<T>() + static_cast<int>(FAIL)", 1),
        ("S<T>() + sizeof(FAIL)", 1),
        ("S<T>() + noexcept(FAIL)", 1),
        ("(true ? FAIL : 1) + S<int>()", 1),
        ("(false && FAIL) + S<int>()", 2),
        ("S<T>() + Box<int>{FAIL}", 1),
        ("S<T>() + Box<int>(FAIL)", 1),
        ("S<T>() + (*new Box<int>(FAIL))", 1),
        ("S<T>() + sizeof(Box<decltype(FAIL)>)", 1),
    ];
    for (f, fail) in FAILS.iter().enumerate() {
        for (n, (form, needs)) in forms.iter().enumerate() {
            each(&format!("around-{f}-{n}"), form, fail, |tag, found| {
                let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
                // The key of a constraint does not say what failed. It also
                // counts what `S<int>()` selects without a token.
                let (state, word) = if is_constraint(tag) {
                    ((*needs + k.misses, 0, false), "unknown")
                } else {
                    ((0, *needs, true), NEEDS)
                };
                assert_eq!((k.unaccounted, k.behind, k.cert), state, "{tag}: {:?}", k.at);
                assert!(k.at.iter().all(|(_, w)| w == word), "{tag}: {:?}", k.at);
            });
        }
    }
}

/// How a type becomes a key: the return type and a default template argument
/// of a deduction, an alias, a partial specialization of a
/// class template and of a variable template.
const TYPE_KINDS: [(&str, &str, &str); 5] = [
    (
        "deduce:q(",
        "template <class T> H<",
        "> q(T *);\nlong q(...);\nlong b = sizeof(q((B *)0));\n",
    ),
    (
        "deduce:q(",
        "template <class T, class = H<",
        ">> int q(T *);\nlong q(...);\nlong b = sizeof(q((B *)0));\n",
    ),
    (
        "alias:Al@",
        "template <class T> using Al = H<",
        ">;\ntemplate <class T> Al<T> q(T *);\nlong q(...);\nlong b = sizeof(q((B *)0));\n",
    ),
    (
        "partial:P@",
        "template <class, class = void> struct P { static constexpr int v = 0; };\n\
         template <class T> struct P<T, Void<",
        ">> { static constexpr int v = 1; };\nint b = P<B>::v;\n",
    ),
    (
        "partial:P@",
        "template <class, class = void> constexpr int P = 0;\n\
         template <class T> constexpr int P<T, Void<",
        ">> = 1;\nint b = P<B>;\n",
    ),
];

const TYPES: &str = "\
template <class...> struct H {};
template <class...> using Void = void;
template <class T, int N> struct Arr {};
template <class T> struct Id { using type = T; };
template <class T> using Miss = typename T::missing;
";

/// Every key of the type `form`, at both levels.
fn each_type(tag: &str, form: &str, mut look: impl FnMut(&str, Option<Key>)) {
    for (k, (name, before, after)) in TYPE_KINDS.iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("behind-{tag}-{k}-{level}");
            let source = format!("{COMMON}{TYPES}{before}{form}{after}");
            let found = key(&tag, level, &source, name);
            look(&format!("{tag}: {before}{form}"), found);
        }
    }
}

/// A name behind a qualifier that failed, or that holds the failure, counts,
/// although no compiler has a scope to look it up in. The certificate is
/// withheld: what an alias drops in front of the failure is not substituted,
/// and no line says so; see spec/ast.md §18.14.15, "Known false certificates",
/// point 4. The name is what keeps such a key from a certificate.
#[test]
fn a_name_behind_a_failed_qualifier_counts() {
    let forms: [(&str, &[&str]); 10] = [
        ("typename T::missing::type", &["type"]),
        ("typename T::missing::type::next", &["next", "type"]),
        ("typename T::num, typename T::missing::type", &["type"]),
        ("decltype(T::missing::value)", &["value"]),
        ("typename T::missing::template apply<int>", &["apply"]),
        ("typename decltype(T::missing)::type", &["type"]),
        ("typename decltype(nofn(T()))::type", &["type"]),
        ("typename decltype(two(T(), 0))::type", &["type"]),
        ("typename Id<typename T::missing>::type", &["type"]),
        ("Arr<T, T::missing::value>", &["value"]),
    ];
    for (n, (form, names)) in forms.into_iter().enumerate() {
        each_type(&format!("qualifier-{n}"), form, |tag, found| {
            let mut k = found.unwrap_or_else(|| panic!("{tag}: went on"));
            // The parameter `T *` of the deduction itself.
            k.at.retain(|(_, w)| w != "parameter-only");
            let state = (u32::try_from(names.len()).unwrap(), 0, false);
            assert_eq!((k.unaccounted, k.behind, k.cert), state, "{tag}: {:?}", k.at);
            let want: Vec<_> =
                names.iter().map(|n| ((*n).to_owned(), "unknown".to_owned())).collect();
            assert_eq!(k.at, want, "{tag}");
        });
    }
}

/// The same with more text beside the failure: the template arguments of a
/// name behind the qualifier, an argument beside the failure inside it, a
/// later argument, and text written in front of the failure that is
/// substituted behind it (g++ substitutes `Trap<T>` in the two pointers to
/// member function).
#[test]
fn a_part_beside_a_failed_qualifier_counts() {
    for (n, form) in [
        "typename T::missing::template apply<Trap<T>>",
        "typename T::missing::template apply<sizeof(Trap<T>)>",
        "typename T::missing::type, Trap<T>",
        "typename T::missing::type, Arr<T, sizeof(Trap<T>)>",
        "typename H<typename T::missing, Trap<T>>::type",
        "typename H<typename T::missing, Arr<T, sizeof(Trap<T>)>>::type",
        "typename decltype(T::missing + hit(T()))::type",
        "typename Id<decltype(nothing(T()) + hit(T()))>::type",
        "typename Id<decltype(any(nothing(T()), hit(T())))>::type",
        "typename T::num::missing, Void<typename T::last>",
        "typename Id<int (Arr<int, sizeof(Trap<T>)>::*)(typename T::missing)>::type",
        "decltype(Id<int (Arr<int, sizeof(Trap<T>)>::*)(typename T::missing)>::value)",
    ]
    .into_iter()
    .enumerate()
    {
        each_type(&format!("beside-qualifier-{n}"), form, |tag, found| {
            let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
            assert!(k.unaccounted > 0 && !k.cert, "{tag}: {:?}", k.at);
        });
    }
}

/// The same in a signature whose template arguments were given. An alias that
/// drops its argument hides the failure from the substitution of the given
/// arguments, so the signature fails later, and the places of a given argument
/// are taken for substituted without a look at the order. The certificate is
/// withheld: what an alias drops in front of the failure is not substituted;
/// see spec/ast.md §18.14.15, "Known false certificates", point 4. g++
/// substitutes `Inj<T>` in the first three.
#[test]
fn a_name_behind_a_failed_qualifier_counts_beside_given_arguments() {
    const GIVEN: &str = "\
template <class...> using Void = void; template <class...> struct Is { using type = void; };
template <class T, int N> struct Arr {}; template <class T> struct Inj {}; struct X {};
";
    for (n, form) in [
        "typename Is<int (Arr<int, sizeof(Inj<T>)>::*)(typename T::missing)>::type",
        "decltype(sizeof(typename T::missing::type) + sizeof(Inj<T>))",
        "typename Is<decltype(sizeof(typename T::missing) + sizeof(Inj<T>))>::type",
        "typename Is<auto (*)(Arr<int, sizeof(Inj<T>)>) -> typename T::missing>::type",
        "typename Is<Inj<T>, typename T::missing>::type",
        "Is<Inj<T>, typename T::missing::type>",
        "typename T::missing::type",
    ]
    .into_iter()
    .enumerate()
    {
        for level in [19, 22] {
            let tag = format!("behind-given-{n}-{level}");
            let source = format!(
                "{GIVEN}template <class T> Void<{form}> c(int);\n\
                 template <class> long c(...);\nlong z = sizeof(c<X>(0));\n"
            );
            let k = key(&tag, level, &source, "deduce:c(").unwrap();
            assert_eq!((k.unaccounted, k.behind, k.cert), (1, 0, false), "{tag}: {form}");
            assert_eq!(k.at, [("type".to_owned(), "unknown".to_owned())], "{tag}: {form}");
        }
    }
}

/// Programs whose value a certificate would hide: `Inj<T>` stands in a leading
/// return type, in an argument that an alias drops, and the failure in a
/// parameter. g++ 13, 14 and 16.1 and clang 19 and 22 substitute `Inj<T>`,
/// whose friend makes the first three programs return 50; kiln does not, and
/// no line of the key shows it. The certificate is withheld: what an alias
/// drops in front of the failure is not substituted; see spec/ast.md
/// §18.14.15, "Known false certificates", point 4. Only the name behind the
/// failed qualifier counts. The last program has no such argument and reads
/// the same.
#[test]
fn a_dropped_argument_in_front_of_a_failed_qualifier_gives_no_certificate() {
    const PROGRAM: &str = "\
template <class...> using Void = void;
struct X {};
struct Flag { friend constexpr int probe(Flag); };
template <class T> struct Inj { friend constexpr int probe(Flag) { return 1; } };
template <class T> DECL;
template <class> long c(...);
long z = sizeof(CALL);
template <class F, int = probe(F{})> constexpr int seen(int) { return 50; }
template <class F> constexpr int seen(long) { return 7; }
int main() { return seen<Flag>(0); }
";
    const DROPPED: &str = "Void<decltype(sizeof(Inj<T>))>*";
    let programs = [
        (format!("{DROPPED} c(typename T::missing::type*)"), "c<X>(nullptr)", "type"),
        (format!("{DROPPED} c(Void<typename T::missing::type>*)"), "c<X>(nullptr)", "type"),
        (format!("{DROPPED} c(decltype(T::missing::value)*)"), "c<X>(nullptr)", "value"),
        ("Void<typename T::x::type> c(int)".to_owned(), "decltype(c<X>(0)) *", "type"),
    ];
    for (n, (decl, call, name)) in programs.iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("behind-dropped-{n}-{level}");
            let source = PROGRAM.replace("DECL", decl).replace("CALL", call);
            let k = key(&tag, level, &source, "deduce:c(").unwrap();
            assert_eq!((k.unaccounted, k.behind, k.cert), (1, 0, false), "{tag}: {:?}", k.at);
            assert_eq!(k.at, [((*name).to_owned(), "unknown".to_owned())], "{tag}");
        }
    }
}

/// In the text of a macro, where places are not ordered, the name behind the
/// failed qualifier counts as in plain text.
#[test]
fn a_name_behind_a_failed_qualifier_in_a_macro() {
    let source = "struct X {};\n\
                  #define RET typename T::missing::type\n\
                  template <class T> RET f(int);\n\
                  template <class T> int f(long);\n\
                  int a = f<X>(0);\n";
    for level in [19, 22] {
        let tag = format!("behind-macro-qualifier-{level}");
        // The key of the other candidate names no lookup.
        let k = key(&tag, level, source, "deduce:f(").unwrap();
        assert_eq!((k.unaccounted, k.behind, k.cert), (1, 0, false), "{tag}: {:?}", k.at);
        assert_eq!(k.at, [("type".to_owned(), "unknown".to_owned())], "{tag}");
    }
}

/// Nothing is listed as behind the failure when that is not on the list, or is
/// known only through the key of another template.
#[test]
fn a_name_behind_another_failure_counts() {
    for (n, form) in
        ["typename T::Open::type", "typename Miss<T>::type", "typename decltype(del(T()))::type"]
            .into_iter()
            .enumerate()
    {
        each_type(&format!("unlisted-qualifier-{n}"), form, |tag, found| {
            let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
            assert!(k.behind == 0, "{tag}: {:?}", k.at);
        });
    }
}

/// The name of a call around the failure counts: its lookup began at the
/// definition and its second half never took place. The operator beside it
/// does not.
#[test]
fn a_called_name_around_the_failure_counts() {
    for (f, fail) in FAILS.iter().enumerate() {
        for (n, (form, names, behind)) in [
            ("h(S<int>(), FAIL)", 1, 0),
            ("any(any(FAIL))", 2, 0),
            ("S<int>() + h(S<int>(), FAIL)", 1, 1),
            ("h(S<int>(), h(S<int>(), FAIL) + S<int>())", 2, 1),
        ]
        .into_iter()
        .enumerate()
        {
            each(&format!("called-{f}-{n}"), form, fail, |tag, found| {
                let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
                // A failed subscript leaves no record, so in a constraint
                // nothing says that its operands were reached. An operator
                // that counts stands for them.
                let front = u32::from(fail.ends_with(']') && behind == 0);
                // Beside it, what `S<int>()` selects without a token.
                let state = if is_constraint(tag) {
                    (names + behind + front + k.misses, 0)
                } else {
                    (names, behind)
                };
                assert_eq!((k.unaccounted, k.behind, k.cert), (state.0, state.1, false), "{tag}");
            });
        }
    }
}

/// An operand beside the one that failed counts, wherever it stands: g++ 13,
/// 14 and 16.1 look it up and instantiate.
#[test]
fn an_operand_beside_the_failure_counts() {
    let forms = [
        "FAIL + hit(T())",
        "any(FAIL, hit(T()))",
        "(true ? FAIL : hit(T()))",
        "(FAIL ? 1 : hit(T()))",
        "Box<int>{FAIL, hit(T())}",
        "FAIL + sizeof(Trap<T>)",
        "FAIL + Trap<T>()",
        "h(FAIL, Trap<T>())",
        "(FAIL, sizeof(Trap<T>))",
        "FAIL + sizeof(typename Trap<T>::type)",
        "(FAIL + S<int>()) + sizeof(Trap<T>)",
    ];
    for (f, fail) in FAILS.iter().enumerate() {
        for (n, form) in forms.iter().enumerate() {
            each(&format!("beside-{f}-{n}"), form, fail, |tag, found| {
                let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
                assert!(k.unaccounted > 0 && !k.cert, "{tag}: {:?}", k.at);
                let open = k.at.iter().filter(|(_, w)| w == "unknown");
                assert!(open.clone().count() > 0, "{tag}: {:?}", k.at);
                let around = open.clone().any(|(t, _)| t == "+" || t == ",");
                assert!(!around || is_constraint(tag), "{tag}: {:?}", k.at);
            });
        }
    }
}

/// A failure in a requires-expression inside the operand is no failure of the
/// operand: every compiler goes on, and kiln does. One in the body of a
/// lambda is a hard error for clang and kiln, and g++ goes on.
#[test]
fn a_failure_the_operand_does_not_share() {
    each("requires", "(requires { FAIL; }) + S<T>()", "T::v", |tag, found| {
        assert!(found.is_none(), "{tag}: stopped");
    });
}

/// A failure that is not on the list (an incomplete class), and a listed one
/// inside an expression that is not (`throw`): the operator around it counts.
#[test]
fn an_unlisted_failure_or_form_takes_nothing_out() {
    for (n, form) in ["-T::Open::v", "&T::Open::v == 0", "-(throw T::v, 1)"].into_iter().enumerate()
    {
        each(&format!("unlisted-{n}"), form, "", |tag, found| {
            let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
            assert!(k.unaccounted > 0 && !k.cert && k.behind == 0, "{tag}: {:?}", k.at);
        });
    }
}

/// Behind a name that is not accessible every compiler goes on to the
/// operator. Kiln stops at a constructor that is not: the operator counts.
#[test]
fn an_access_failure_ends_nothing() {
    for form in ["T(1) + S<int>()", "h(S<int>(), T(1))"] {
        each(&format!("access-{}", form.len()), form, "", |tag, found| {
            let k = found.unwrap_or_else(|| panic!("{tag}: went on"));
            assert!(k.unaccounted > 0 && !k.cert && k.behind == 0, "{tag}: {:?}", k.at);
        });
    }
}

/// Seven programs whose value g++ 13 and 14 change (7 becomes 50) when `E`
/// moves to `acme`: they go on behind the operand that failed, find
/// `acme::hit` by argument-dependent lookup and instantiate `K<int>` for a
/// conversion, which defines `flag`. Clang 19 and 22 keep 7. The operand that
/// is looked up there counts on the key that holds it.
#[test]
fn an_operand_whose_lookup_changes_a_value_counts() {
    const HEAD: &str = "\
struct Tag {};
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
";
    const CLASS: &str = "\
template <class T, class U = void> struct X { static constexpr int v = 7; };
template <class T> struct V { using type = void; };
template <class T> struct X<T, typename V<decltype(EXPR)>::type> { static constexpr int v = 9; };
namespace legacy { struct E { int v; }; }
constexpr int x = X<legacy::E>::v;
";
    const CALL: &str = "\
template <class T> constexpr char (&h(...))[7];
FUNCTION
namespace legacy { struct E { int v; }; }
constexpr int x = sizeof(h<legacy::E>(0));
";
    const TAIL: &str = "\
constexpr int value = __builtin_constant_p(flag(Tag{})) ? 50 : x;
static_assert(value == 7);
";
    let class = |before: &str, expr: &str| before.to_owned() + &CLASS.replace("EXPR", expr);
    let call = |f: &str| CALL.replace("FUNCTION", f);
    let alias = "template <class U> using al = decltype(miss(U()));\n";
    let programs = [
        ("partial:X@", "hit", class(alias, "al<T>() + hit(T())")),
        (
            "partial:X@",
            "wrap",
            class(
                &format!("template <class U> auto wrap(U u) -> decltype(hit(u));\n{alias}"),
                "al<T>() + wrap(T())",
            ),
        ),
        (
            "partial:X@",
            "hit",
            class(
                "template <class U, class Z = decltype(miss(U()))> struct D { using type = int; };\n",
                "(typename D<T>::type(), hit(T()))",
            ),
        ),
        (
            "deduce:g(",
            "hit",
            call(
                "template <class T> auto g(T) -> decltype(miss(T()) + hit(T()));\n\
                 template <class T> constexpr char (&h(int, decltype(g(T())) * = 0))[9];",
            ),
        ),
        (
            "deduce:h(int",
            "hit",
            call(
                "template <class T> constexpr auto h(int) -> char (&)[sizeof(miss(T()) + hit(T())) + 9];",
            ),
        ),
        (
            "deduce:h(int",
            "hit",
            call(
                "template <class T, class U = decltype(miss(T()) + hit(T()))> constexpr char (&h(int))[9];",
            ),
        ),
        (
            "deduce:h(int",
            "hit",
            call(
                "template <class T> constexpr char (&h(int, char (*)[noexcept(miss(T()) + hit(T())) + 1] = 0))[9];",
            ),
        ),
    ];
    for (n, (name, operand, text)) in programs.iter().enumerate() {
        for level in [19, 22] {
            let tag = format!("behind-value-{n}-{level}");
            let k = key(&tag, level, &format!("{HEAD}{text}{TAIL}"), name).unwrap();
            assert!(k.unaccounted > 0 && !k.cert, "{tag}: {:?}", k.at);
            let word = |t: &str| k.at.iter().find(|x| x.0 == t).map(|x| x.1.as_str());
            assert_eq!(word(operand), Some("unknown"), "{tag}: {:?}", k.at);
            assert_eq!(word("+").or(word(",")), Some(NEEDS), "{tag}: {:?}", k.at);
        }
    }
}

/// The later elements of a pack expansion behind each kind of failure. Every
/// compiler stops behind the ones in `ENDS`; clang 19 and 22 go on behind a
/// deleted function, clang 19 behind an array of size zero.
#[test]
fn elements_behind_a_failed_one() {
    const PACK: &str = "\
struct Ok {
  using t = int; static constexpr int v = 1, n = 1;
  int operator*(); int operator+(int); int operator[](int); int operator()(int);
  int f(int); friend int nd(Ok);
};
template <class T> struct Tr : Ok { static_assert(sizeof(T) == 0, \"TRAP\"); };
struct No { static constexpr int n = 0; int f(int, int); };
struct Amb { int f(int, int = 0); int f(int, long = 0); };
int g(Ok); int g(No) = delete;
int g2(Ok); int g2(Amb, int = 0); int g2(Amb, long = 0);
int g3(Ok);
template <class T, class...> using First = T;
";
    const ENDS: [(&str, &str); 12] = [
        ("typename U::t", "No"),
        ("typename U::t", "int"),
        ("decltype(U::v)", "No"),
        ("decltype(U::v)", "int"),
        ("decltype(nd(U()))", "No"),
        ("decltype(g3(U()))", "No"),
        ("decltype(g2(U()))", "Amb"),
        ("decltype(U().f(1))", "No"),
        ("decltype(U().f(1))", "Amb"),
        ("decltype(*U())", "No"),
        ("decltype(U() + 1)", "No"),
        ("decltype(U()(1))", "No"),
    ];
    const NOT: [(&str, &str); 2] = [("decltype(g(U()))", "No"), ("int[U::n]", "No")];
    let source = |pattern: &str, bad: &str| {
        format!(
            "{PACK}template <class... U> auto q(int) -> First<int, {pattern}...>;\n\
             template <class...> long q(...);\nlong b = sizeof(q<Ok, {bad}, Tr<int>>(0));\n"
        )
    };
    for level in [19, 22] {
        for (n, (pattern, bad)) in ENDS.iter().enumerate() {
            let tag = format!("behind-pack-{n}-{level}");
            let k = key(&tag, level, &source(pattern, bad), "deduce:q(").unwrap();
            assert!(k.unaccounted == 0 && k.behind > 0 && k.cert, "{tag}: {pattern}: {:?}", k.at);
            let word = |(_, w): &(String, String)| w == "pack-element-after-failed";
            assert!(k.at.iter().any(word), "{tag}: {:?}", k.at);
        }
        for (n, (pattern, bad)) in NOT.iter().enumerate() {
            let tag = format!("behind-pack-not-{n}-{level}");
            let k = key(&tag, level, &source(pattern, bad), "deduce:q(").unwrap();
            assert!(k.unaccounted > 0 && k.behind == 0 && !k.cert, "{tag}: {pattern}: {:?}", k.at);
        }
    }
}

/// A failure that no lookup of the key records (a cast whose conversion
/// function is not there) takes nothing out, and the attempt has a key: its
/// readers were certified before.
#[test]
fn a_failure_without_a_record_is_not_silent() {
    for (n, cast) in ["static_cast<int *>(T())", "(int *)T()"].into_iter().enumerate() {
        let source = format!(
            "struct Yes {{ using t = int; }};\nstruct No {{}};\n\
             template <class T> struct Id {{ using type = T; }};\n\
             template <class T, class...> using First = T;\n\
             template <class T> auto q(int) -> First<Yes, decltype({cast}), typename Id<T>::type>;\n\
             template <class> No q(...);\n\
             template <class T> struct W : decltype(q<T>(0)) {{}};\n\
             template <class T> using R = typename W<T>::t;\n\
             template <class T> auto top(int) -> R<T>;\ntemplate <class> long top(...);\n\
             long b = sizeof(top<No>(0));\n"
        );
        for level in [19, 22] {
            let tag = format!("behind-cast-{n}-{level}");
            let of = |name: &str| key(&tag, level, &source, name).unwrap();
            let q = of("deduce:q(");
            assert!(q.unaccounted > 0 && q.behind == 0 && !q.cert, "{tag}: {:?}", q.at);
            for reader in ["base-clause:W@", "alias:R@", "deduce:top("] {
                assert!(!of(reader).cert, "{tag}: {reader}");
            }
        }
    }
}
