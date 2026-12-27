//! WP-6333: a substitution key (spec/ast.md §18.14.1) names the closures of
//! the first attempt, also when a repeat of a failed function template
//! deduction made it. The program can tell the attempts apart, so a key that
//! a repeat shares with the first attempt certifies nothing. The names that
//! this misses are listed in §18.14.1 (WP-6754); no program here has one.
//!
//! - Every program of two grids (what the two identities differ in, the kind
//!   of the key that hides the difference, the order of the two) compiles
//!   with keys on, and its shared key is `diverged`. The control without
//!   the second identity is certified where a key of that form can be, and
//!   the edit that a certificate would have hidden changes the program's
//!   meaning. In the first grid one identity names closures of both
//!   attempts; in the second each names one, and a constraint compares it
//!   with the other.
//! - With three attempts, a member of the classes they made has one name.
//! - One program for each condition of the renaming that the grids do not
//!   need: a member template, a pack, an unnamed member, a name, a call
//!   operator's constraint, an alias beside a closure.
//! - The same keys come from text, from a PCH and from a module, with the
//!   repeat before and after the restore.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_ast::written_refs::SubstKind;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use scratch::scratch;

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, level: &str, args: &[&str]) -> Out {
    let exe: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe)
        .args(["-std=c++20", "--target=x86_64-unknown-linux-gnu", level])
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

/// `f`'s signature makes a closure and fails until `Inc` is complete; both
/// attempts give their closure to `leak(R<1>)` and `leak(R<2>)`. `@TYPES@`
/// declares the type over them, `@FIRST@` is what the first attempt forms,
/// `@SPECIAL@` can name `L<1>` and `L<2>`. Every class over the closures has
/// the base `All`.
const ATTEMPTS: &str = r"
template <int N> struct R { friend constexpr auto leak(R); };
template <int N, class T> struct Leak {
  friend constexpr auto leak(R<N>) { return static_cast<T *>(nullptr); }
};
struct No {};
struct All { using all = char; };
template <class T> char q(...);
template <class T> auto q(int) -> char (&)[sizeof(typename T::qq) - 2];
template <class X> struct Next;
@TYPES@
char dc(...);
struct Inc;
template <class T> struct Dep { using type = Inc; };
template <class T, int = sizeof(typename Dep<T>::type)> constexpr bool armed(int) { return true; }
template <class T> constexpr bool armed(...) { return false; }
template <class T, bool> struct Gate { char x[sizeof(Leak<1, T>)]; @FIRST@ };
template <class T> struct Gate<T, true> { char x[sizeof(Leak<2, T>)]; using type = char; };
template <class T, bool B = armed<T>(0)> struct G : Gate<T, B> {};
template <class T> auto f(T t) -> typename G<decltype([] { return 0; })>::type;
int f(...);
static_assert(sizeof(f(0)) == sizeof(int));
struct Inc {};
static_assert(sizeof(f(0)) == 1);
template <class T> struct Un;
template <class T> struct Un<T *> { using type = T; };
template <int N> using L = typename Un<decltype(leak(R<N>{}))>::type;
@SPECIAL@
template <class T, int> struct Step;
char go(...);
char h(...);
template <bool> struct En {};
template <> struct En<true> { using t = char (&)[2]; };
@KIND@
template <class X> struct Next { @NEXT@ };
template <class T, int> struct Step { typename @HELD@::next m; };
template <class T> struct Step<T, 2> { using none = void; };
@USES@
";

/// What the shared name hides: the value a key reads of a type `@`, and the
/// definition of that type for the second identity, before and after an edit.
/// A value that names nothing of `@` is multiplied with `sizeof(@::all)`,
/// which is 1: an alias or partial key that completes a class made from a
/// template and names nothing of it is not certified (WP-6366), so the
/// control would not be either. `all` is one declaration for both identities.
struct Difference {
    name: &'static str,
    /// 1 before the edit, 2 after it.
    value: &'static str,
    /// The base clause and the member.
    before: (&'static str, &'static str),
    after: (&'static str, &'static str),
    /// The member of the type for the first identity.
    first: &'static str,
}

const DIFFERENCES: &[Difference] = &[
    // A candidate only an associated class of the second identity's type brings.
    Difference {
        name: "adl",
        value: "sizeof(dc(@{})) * sizeof(typename @::all)",
        before: (": B0", ""),
        after: (": B0", ""),
        first: "",
    },
    // A member of a base, and members of the class itself.
    Difference {
        name: "base",
        value: "@::bw",
        before: (": B0", ""),
        after: (": B0", ""),
        first: "static constexpr int bw = 1;",
    },
    Difference {
        name: "member",
        value: "@::w",
        before: ("", "static constexpr int w = 1;"),
        after: ("", "static constexpr int w = 2;"),
        first: "static constexpr int w = 1;",
    },
    Difference {
        name: "function",
        value: "@::fn(0)",
        before: ("", "static constexpr int fn(int) { return 1; }"),
        after: ("", "static constexpr int fn(int) { return 2; }"),
        first: "static constexpr int fn(int) { return 1; }",
    },
    Difference {
        name: "enumerator",
        value: "int(@::k)",
        before: ("", "enum K { k = 1 };"),
        after: ("", "enum K { k = 2 };"),
        first: "enum K { k = 1 };",
    },
    Difference {
        name: "size",
        value: "sizeof(@)",
        before: ("", "char s[1];"),
        after: ("", "char s[2];"),
        first: "char s[1];",
    },
    // Properties of the class that no lookup finds: `all` is one declaration
    // of both identities, before and after the edit.
    Difference {
        name: "base-of",
        value: "(1 + __is_base_of(No, @)) * sizeof(typename @::all)",
        before: ("", ""),
        after: (": No", ""),
        first: "",
    },
    Difference {
        name: "convertible",
        value: "(1 + __is_convertible(@, int)) * sizeof(typename @::all)",
        before: ("", ""),
        after: ("", "operator int();"),
        first: "",
    },
    Difference {
        name: "constructible",
        value: "(1 + __is_constructible(@, int)) * sizeof(typename @::all)",
        before: ("", ""),
        after: ("", "@(int);"),
        first: "",
    },
    Difference {
        name: "empty",
        value: "(1 + __is_empty(@)) * sizeof(typename @::all)",
        before: ("", "char s;"),
        after: ("", ""),
        first: "char s;",
    },
    Difference {
        name: "polymorphic",
        value: "(1 + __is_polymorphic(@)) * sizeof(typename @::all)",
        before: ("", ""),
        after: ("", "virtual void vf();"),
        first: "",
    },
    // A new name that a failed substitution looked for.
    Difference {
        name: "new-name",
        value: "sizeof(q<@>(0))",
        before: ("", ""),
        after: ("", "using qq = int;"),
        first: "",
    },
];

/// How the key that hides the difference is written: its declaration, over
/// `@V@`, and the condition over a type that `go` and `h` test.
const KINDS: &[(&str, &str, &str)] = &[
    (
        "partial",
        "template <class T, class = void> struct M { static constexpr int v = 0; };
         template <class T> struct M<T, typename Step<T, (@V@)>::none> { static constexpr int v = 1; };",
        "M<@T@>::v == 1",
    ),
    (
        "alias",
        "template <class T> using M = typename Step<T, (@V@)>::none;",
        "__is_same(M<@T@>, void)",
    ),
    (
        "default",
        "template <class T, class U = typename Step<T, (@V@)>::none> struct M {
           static constexpr int v = 1; };",
        "M<@T@>::v == 1",
    ),
    ("sat", "template <class T> concept M = requires { typename Step<T, (@V@)>::none; };", "M<@T@>"),
];

/// How the program tells the attempts' closures `L1` and `L2` apart.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tell {
    /// `Pair<L2, L1>` is another specialization than `Pair<L1, L1>`.
    Pair,
    /// The keys are over `L1` and `L2` alone, and the constraint of a
    /// partial specialization of `Tr` compares them with `L2`.
    Compare,
    /// `Tr<L2>` is an explicit specialization. No key over `Tr` is
    /// certified then, also without a repeat: only the routes use it.
    Explicit,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Order {
    /// Only the first attempt's identity: the control.
    Control,
    /// The first attempt's identity, then the one that gets its name.
    FirstThenOther,
    OtherThenFirst,
    /// The first attempt's while the other is open (`Tell::Pair` only).
    FirstInsideOther,
}

fn program(
    tell: Tell,
    d: &Difference,
    kind: (&str, &str, &str),
    order: Order,
    edited: bool,
) -> String {
    let (base, member) = if edited { d.after } else { d.before };
    let base = if base.is_empty() { ": All".to_owned() } else { format!("{base}, All") };
    let (friend, bw) = if edited { ("char (&dc(B0))[2]", 2) } else { ("char dc(B0, No *)", 1) };
    let class = if tell == Tell::Pair { "Pair" } else { "Tr" };
    let member = member.replace('@', class);
    let b0 = format!("struct B0 {{ friend {friend}; static constexpr int bw = {bw}; }};");
    let on = |t: &str| kind.2.replace("@T@", t);
    let (types, special, formed, value, decls, first, other) = match tell {
        Tell::Pair => (
            format!(
                "{b0}
                 template <class X, class Y> struct Pair {base} {{ using next = Next<Y>; {member} }};
                 template <class X> struct Pair<X, X> : All {{ using next = No; {} }};",
                d.first
            ),
            String::new(),
            "char y[sizeof(Pair<T, T>)];",
            d.value.replace('@', "T"),
            format!(
                "template <class X, class Y> auto go(X *, Y *) -> typename En<{}>::t;
                 template <class X> auto h(X *) -> typename En<{}>::t;",
                on("Pair<X, Y>"),
                on("Pair<X, X>")
            ),
            "static_assert(sizeof(h(leak(R<1>{}))) == 1);\n",
            "static_assert(sizeof(go(leak(R<2>{}), leak(R<1>{}))) == 1);\n",
        ),
        Tell::Compare | Tell::Explicit => (
            format!("{b0}\ntemplate <class X> struct Tr : All {{ using next = No; {} }};", d.first),
            format!(
                "{} {base} {{ using next = No; {member} }};",
                if tell == Tell::Explicit {
                    "template <> struct Tr<L<2>>"
                } else {
                    "template <class X> requires (__is_same(X, L<2>)) struct Tr<X>"
                }
            ),
            if tell == Tell::Explicit { "" } else { "char y[sizeof(Tr<T>)];" },
            d.value.replace('@', if tell == Tell::Explicit { "T" } else { "Tr<T>" }),
            format!(
                "template <class X> auto h(X *) -> typename En<{}>::t;",
                on(if tell == Tell::Explicit { "Tr<X>" } else { "X" })
            ),
            "static_assert(sizeof(h(leak(R<1>{}))) == 1);\n",
            "static_assert(sizeof(h(leak(R<2>{}))) == 1);\n",
        ),
    };
    let uses = match order {
        Order::Control => first.to_owned(),
        Order::FirstThenOther => format!("{first}{other}"),
        Order::OtherThenFirst => format!("{other}{first}"),
        Order::FirstInsideOther => other.to_owned(),
    };
    let next = if order == Order::FirstInsideOther {
        "decltype(h(static_cast<X *>(nullptr))) a;"
    } else {
        ""
    };
    let held = if tell == Tell::Compare { "Tr<T>" } else { "T" };
    ATTEMPTS
        .replace("@TYPES@", &types)
        .replace("@FIRST@", formed)
        .replace("@SPECIAL@", &special)
        .replace("@KIND@", &format!("{}\n{decls}", kind.1.replace("@V@", &value)))
        .replace("@NEXT@", next)
        .replace("@HELD@", held)
        .replace("@USES@", &uses)
}

/// The account of each key of the template `M`, one per key.
fn accounts(dump: &str) -> Vec<&str> {
    dump.lines()
        .filter(|l| {
            l.starts_with("keys  key=")
                && l.split_once(':').is_some_and(|(_, l)| {
                    l.starts_with("M@") || l.starts_with("M(") || l.contains(">::M(")
                })
        })
        .filter_map(|l| l.rfind(" rows=").map(|i| &l[i..]))
        .collect()
}

const KEYS: [&str; 3] = ["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"];

/// Whether every key of `M` is there and certifies nothing.
fn uncertified(keys: &[&str]) -> bool {
    !keys.is_empty() && keys.iter().all(|a| a.contains(" diverged") && a.ends_with(" cert=0"))
}

/// What is wrong with the programs of one difference and kind, if anything.
fn check(
    dir: &Path,
    level: &str,
    tell: Tell,
    d: &Difference,
    kind: (&str, &str, &str),
) -> Vec<String> {
    let mut faults = Vec::new();
    let orders =
        [Order::Control, Order::FirstThenOther, Order::OtherThenFirst, Order::FirstInsideOther];
    let orders = if tell == Tell::Pair { &orders[..] } else { &orders[..3] };
    for &order in orders {
        let id = format!("{tell:?}-{}-{}-{order:?}{level}", d.name, kind.0);
        let mut fault = |s: String| faults.push(format!("{id}: {s}"));
        let (file, new) = (format!("{id}.cpp"), format!("{id}-edited.cpp"));
        std::fs::write(dir.join(&file), program(tell, d, kind, order, false)).unwrap();
        let out = kiln(dir, level, &[&KEYS[..], &[&file]].concat());
        if out.code != 0 {
            fault(format!("exit {}: {}", out.code, out.stderr));
            continue;
        }
        let keys = accounts(&out.stdout);
        if order == Order::Control {
            // Never certified over a type that is made from a template: a
            // read of its size, and any constraint (WP-5645).
            let open = d.name == "size" || kind.0 == "sat";
            if !open && !keys.iter().any(|a| a.ends_with(" cert=1")) {
                fault(format!("not certified without the repeat: {keys:?}"));
            }
            continue;
        }
        if !uncertified(&keys) {
            fault(format!("{keys:?}"));
        }
        std::fs::write(dir.join(&new), program(tell, d, kind, order, true)).unwrap();
        if kiln(dir, level, &["-fsyntax-only", &new]).code != 1 {
            fault("the edit changes nothing".to_owned());
        }
    }
    faults
}

/// Runs `job` on every item of `work`, on a few threads.
fn each<T: Sync>(work: &[T], job: impl Fn(&T) -> Vec<String> + Sync) {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut faults = Vec::new();
        while let Some(w) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
            faults.extend(job(w));
        }
        faults
    };
    let faults: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..4).map(|_| s.spawn(run)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

fn grid(tell: Tell) {
    let dir = scratch(&format!("attempt-names-{tell:?}"));
    let mut work = Vec::new();
    for level in LEVELS {
        for d in DIFFERENCES {
            work.extend(KINDS.iter().map(|&kind| (level, d, kind)));
        }
    }
    each(&work, |&(level, d, kind)| check(&dir, level, tell, d, kind));
}

#[test]
fn an_identity_over_two_attempts_is_not_certified() {
    grid(Tell::Pair);
}

#[test]
fn an_identity_that_a_constraint_tells_apart_is_not_certified() {
    grid(Tell::Compare);
}

/// Every kind of key whose name a repeat can share: its name in the dump,
/// the template `M` over a value of `@`, and a use that is 1. The last two
/// close in other functions than the rest. The first two name a member of the
/// class, as in [`Difference`].
const PLACES: &[(&str, &str, &str)] = &[
    (
        "partial",
        "template <class T, class U = int> struct M { static constexpr int v = 0; };
         template <class T> struct M<T, typename Num<sizeof(dc(T{})) * sizeof(typename T::all)>::t> {
           static constexpr int v = sizeof(dc(T{})); };",
        "M<@>::v",
    ),
    (
        "alias",
        "template <class T> using M = Num<sizeof(dc(T{})) * sizeof(typename T::all)>;",
        "M<@>::v",
    ),
    (
        "default",
        "template <class T, int N = sizeof(dc(T{}))> struct M { static constexpr int v = N; };",
        "M<@>::v",
    ),
    (
        "nttp-type",
        "template <class T, typename Num<sizeof(dc(T{}))>::t N> struct M {
           static constexpr int v = 1; };",
        "M<@, 1>::v",
    ),
    ("sat", "template <class T> concept M = sizeof(dc(T{})) == 1;", "int(M<@>)"),
    ("base-clause", "template <class T> struct M : Num<sizeof(dc(T{}))> {};", "M<@>::v"),
    (
        "var-init",
        "template <class T> constexpr int M = __is_constructible(T);
         template <class T> struct Z : Num<M<T>> {};",
        "Z<@>::v",
    ),
    (
        "constexpr-body",
        "template <class T> constexpr int M() { return __is_same(T, No) ? 2 : 1; }
         template <class T> struct Z : Num<M<T>()> {};",
        "Z<@>::v",
    ),
    (
        "deduce",
        "template <class T> auto M(T *) -> typename Num<sizeof(dc(T{}))>::none;
         char M(...);",
        "int(sizeof(M(static_cast<@ *>(nullptr))))",
    ),
    // The arguments of this one are the same in both attempts: its template
    // is a member of the class.
    (
        "deduce",
        "template <class T> struct Has {
           template <class U> static auto M(U *) -> typename Num<__is_empty(T) * sizeof(U)>::none;
           static char M(...); };",
        "int(sizeof(Has<@>::M(static_cast<int *>(nullptr))))",
    ),
];

#[test]
fn every_kind_of_key_that_a_repeat_shares_is_uncertified() {
    let dir = scratch("attempt-names-places");
    let types = "struct B0 { friend char dc(B0, No *); };
        template <class X, class Y> struct Pair : B0, All {};
        template <class X> struct Pair<X, X> : All {};";
    let (one, two) = ("Pair<L<1>, L<1>>", "Pair<L<2>, L<1>>");
    let mut work = Vec::new();
    for level in LEVELS {
        for place in PLACES {
            // The control, the first attempt's identity first, and last.
            for uses in [vec![one], vec![one, two], vec![two, one]] {
                work.push((level, place, uses));
            }
        }
    }
    each(&work, |(level, (name, decl, value), uses)| {
        let uses: Vec<String> = uses
            .iter()
            .map(|t| format!("static_assert({} == 1);", value.replace('@', t)))
            .collect();
        let id = format!("{name}{}-{}{}{level}", decl.len(), uses.len(), uses[0].contains("L<2>"));
        let text = ATTEMPTS
            .replace("@TYPES@", types)
            .replace("@FIRST@", "char y[sizeof(Pair<T, T>)];")
            .replace(
                "@SPECIAL@",
                "template <int N> struct Num { static constexpr int v = N; using t = int; };",
            )
            .replace("@KIND@", decl)
            .replace("@NEXT@", "")
            .replace("@HELD@", "T")
            .replace("@USES@", &uses.join("\n"));
        std::fs::write(dir.join(format!("{id}.cpp")), text).unwrap();
        let out = kiln(&dir, level, &[&KEYS[..], &[&format!("{id}.cpp")]].concat());
        let keys = accounts(&out.stdout);
        let certified = !keys.is_empty() && keys.iter().all(|a| a.ends_with(" cert=1"));
        // See `check` for the constraint.
        let good = if uses.len() == 1 { certified || *name == "sat" } else { uncertified(&keys) };
        let of_kind = out
            .stdout
            .lines()
            .any(|l| l.starts_with(&format!("keys  key={name}:")) && accounts(l).len() == 1);
        if out.code == 0 && good && of_kind {
            Vec::new()
        } else {
            vec![format!("{id}: exit {}, {keys:?}\n{}", out.code, out.stderr)]
        }
    });
}

/// Three attempts: two fail, one for each of `I1` and `I2`, and the third
/// holds. `@FIRST@` is what the first forms of its closure `T`.
const THREE_ATTEMPTS: &str = r"
template <int N> struct R { friend constexpr auto leak(R); };
template <int N, class T> struct Leak {
  friend constexpr auto leak(R<N>) { return static_cast<T *>(nullptr); }
};
struct No {};
template <class X> struct Tr {
  struct In { using next = No; static constexpr int w = 1; };
  template <class U> struct Mt { using next = No; static constexpr int w = 1; };
};
template <class X, class Y> struct Pr : Tr<X> {
  struct In { using next = No; static constexpr int w = 1; };
};
template <class X> struct Pr<X, X> : Tr<X> {
  struct In { using next = No; static constexpr int w = 1; };
};
struct I1;
struct I2;
template <class T> struct D1 { using type = I1; };
template <class T> struct D2 { using type = I2; };
template <class T, int = sizeof(typename D1<T>::type)> constexpr int a1(int) { return 1; }
template <class T> constexpr int a1(...) { return 0; }
template <class T, int = sizeof(typename D2<T>::type)> constexpr int a2(int) { return 1; }
template <class T> constexpr int a2(...) { return 0; }
template <class T, int> struct Gate { char x[sizeof(Leak<1, T>)]; @FIRST@ };
template <class T> struct Gate<T, 1> { char x[sizeof(Leak<2, T>)]; };
template <class T> struct Gate<T, 2> { char x[sizeof(Leak<3, T>)]; using type = char; };
template <class T, int B = a1<T>(0) + a2<T>(0)> struct G : Gate<T, B> {};
template <class T> auto f(T t) -> typename G<decltype([] { return 0; })>::type;
int f(...);
static_assert(sizeof(f(0)) == sizeof(int));
struct I1 {};
static_assert(sizeof(f(0)) == sizeof(int));
struct I2 {};
static_assert(sizeof(f(0)) == 1);
template <class T> struct Un;
template <class T> struct Un<T *> { using type = T; };
template <int N> using L = typename Un<decltype(leak(R<N>{}))>::type;
template <class T, int> struct Step;
template <bool> struct En {};
template <> struct En<true> { using t = char (&)[2]; };
template <class T, class = void> struct M { static constexpr int v = 0; };
template <class T> struct M<T, typename Step<T, T::w>::none> { static constexpr int v = 1; };
template <class X> auto k(X *) -> typename En<M<X>::v == 1>::t;
char k(...);
template <class T, int> struct Step { typename T::next m; };
template <class T> struct Step<T, 2> { using none = void; };
";

/// The type of a member of the class that attempt `n` made.
type MemberOf = fn(usize) -> String;

/// The class of the first attempt can be incomplete, so that it has no
/// members, and the classes with one name can come from different partial
/// specializations. A member of each has one name too: the table's check
/// stops the program if it does not.
#[test]
fn members_of_classes_with_one_name_have_one_name() {
    const ORDERS: [[usize; 3]; 6] =
        [[1, 2, 3], [1, 3, 2], [2, 1, 3], [2, 3, 1], [3, 1, 2], [3, 2, 1]];
    let dir = scratch("attempt-names-members");
    let forms: [(&str, &str, MemberOf); 4] = [
        ("incomplete", "char y[sizeof(Tr<T> *)];", |n| format!("typename Tr<L<{n}>>::In")),
        ("template", "char y[sizeof(Tr<T> *)];", |n| {
            format!("typename Tr<L<{n}>>::template Mt<int>")
        }),
        ("complete", "char y[sizeof(Tr<T>)];", |n| format!("typename Tr<L<{n}>>::In")),
        ("partial", "", |n| format!("typename Pr<L<{n}>, L<{}>>::In", n.min(2))),
    ];
    let mut work = Vec::new();
    for level in LEVELS {
        for form in forms {
            work.extend(ORDERS.iter().map(|order| (level, form, order)));
        }
    }
    each(&work, |(level, (form, first, member), order)| {
        let mut text = THREE_ATTEMPTS.replace("@FIRST@", first);
        for &n in *order {
            let member = member(n);
            writeln!(text, "static_assert(sizeof(k(static_cast<{member} *>(nullptr))) == 1);")
                .unwrap();
        }
        let id = format!("{form}-{order:?}{level}").replace([' ', '[', ']', ','], "");
        std::fs::write(dir.join(format!("{id}.cpp")), text).unwrap();
        let out = kiln(&dir, level, &[&KEYS[..], &[&format!("{id}.cpp")]].concat());
        let keys = accounts(&out.stdout);
        if out.code == 0 && uncertified(&keys) {
            Vec::new()
        } else {
            vec![format!("{id}: exit {}, {keys:?}\n{}", out.code, out.stderr)]
        }
    });
}

/// `B0` and `B2` bring their own friend, so a call of `dc` tells which of
/// them its argument is made from.
const FRIENDS: &str = "struct B0 { friend char (&dc(B0))[1]; };
struct B2 { friend char (&dc(B2))[2]; };
template <int N> struct Num { static constexpr int v = N; };
";

/// `ATTEMPTS` without its own keys: `types` before the attempts, `decls`,
/// which can name `L<1>` and `L<2>`, and `uses` after them.
fn after_attempts(types: &str, decls: &str, uses: &str) -> String {
    ATTEMPTS
        .replace("@TYPES@", &format!("{FRIENDS}{types}"))
        .replace("@FIRST@", "")
        .replace("@SPECIAL@", decls)
        .replace("@KIND@", "")
        .replace("@NEXT@", "")
        .replace("@HELD@", "T")
        .replace("@USES@", uses)
}

/// The key lines of the dump of `text` whose text has `part`, which must
/// compile with keys and the dump.
fn keys_with(dir: &Path, level: &str, text: &str, part: &str) -> Vec<String> {
    let file = format!("t{level}.cpp");
    std::fs::write(dir.join(&file), text).unwrap();
    let out = kiln(dir, level, &[&KEYS[..], &[&file]].concat());
    assert_eq!(out.code, 0, "{level}: {}", out.stderr);
    let keys = out.stdout.lines().filter(|l| l.starts_with("keys  key=") && l.contains(" cert="));
    keys.filter(|l| l.contains(part)).map(str::to_owned).collect()
}

/// Checks that `text` has one key of the alias `M`, that it is `diverged`,
/// and that `name` is in it.
fn one_uncertified_key(what: &str, text: &str, name: &str) {
    let dir = scratch(&format!("attempt-names-{what}"));
    for level in LEVELS {
        let keys = keys_with(&dir, level, text, "key=alias:M@");
        let good = matches!(&keys[..], [k] if k.contains(" diverged cert=0") && k.contains(name));
        assert!(good, "{level}: {keys:#?}");
    }
}

/// A member template of `Pair<L2, L1>` and that of `Pair<L1, L1>` are two
/// templates with one name, so the specializations of both are looked through
/// for the first one made.
#[test]
fn specializations_of_member_templates_with_one_name_have_one_name() {
    let text = after_attempts(
        "template <class X, class Y> struct Pair { template <class T> struct In : B2 {}; };
         template <class X> struct Pair<X, X> { template <class T> struct In : B0 {}; };",
        "template <class T> using M = Num<sizeof(dc(T{}))>;",
        "typename Pair<L<1>, L<1>>::template In<int> made;
         static_assert(M<typename Pair<L<2>, L<1>>::template In<int>>::v == 2);
         static_assert(M<typename Pair<L<1>, L<1>>::template In<int>>::v == 1);",
    );
    one_uncertified_key("member-template", &text, "::In<int>");
}

/// The recorded spelling has the first attempt's closure inside a pack too:
/// the table's check compares it with the key's arguments and stops the
/// program if they differ. `Al` is an alias, so the spelling is not the
/// canonical list.
#[test]
fn a_spelling_with_a_pack_names_the_first_attempts_closure() {
    let text = after_attempts(
        "",
        "using Al = B2;
         template <class... T> using M = Num<sizeof(dc(T{}...))>;",
        "static_assert(M<Al, L<2>>::v == 1);
         static_assert(M<Al, L<1>>::v == 1);",
    );
    one_uncertified_key("pack", &text, "");
}

/// The nameless members of two classes from one template are matched by the
/// declaration they are made from, not by their place: `Tr<L1>` makes the
/// closure of `q` before the struct of `a`, `Tr<L2>` after it.
#[test]
fn an_unnamed_member_is_matched_by_its_declaration() {
    let text = after_attempts(
        "template <class X> struct Bs { friend char (&dc(Bs))[1]; };
         template <class P, class X> struct Early { static constexpr int v = 1; };
         template <class X> struct Tr {
           static constexpr int q = [] { return 1; }();
           char s[Early<Tr, X>::v];
           struct : Bs<X> {} a;
         };",
        "template <class P> struct Early<P, L<1>> { static constexpr int v = P::q; };
         template <class T> using M = Num<sizeof(dc(T{}))>;",
        "static_assert(M<decltype(Tr<L<2>>::a)>::v == 1);
         static_assert(M<decltype(Tr<L<1>>::a)>::v == 1);",
    );
    one_uncertified_key("unnamed-member", &text, "(unnamed struct");
}

/// Members of classes from different partial specializations are matched
/// among those of one name: `In` does not get the name of `Other`, which is at
/// its place.
#[test]
fn a_member_does_not_take_the_name_of_another() {
    let text = after_attempts(
        "template <class X, class Y> struct Pair { template <class T> struct In : B2 {}; };
         template <class X> struct Pair<X, X> {
           template <class T> struct Other {};
           template <class T> struct In : B0 {};
         };",
        "template <class T> using M = Num<sizeof(dc(T{}))>;",
        "typename Pair<L<1>, L<1>>::template Other<int> made;
         static_assert(M<typename Pair<L<2>, L<1>>::template In<int>>::v == 2);
         static_assert(M<typename Pair<L<1>, L<1>>::template In<int>>::v == 1);",
    );
    one_uncertified_key("member-name", &text, "::In<int>");
}

/// A constraint of the closure's own call operator has the arguments `<int>`
/// in both attempts. Only its template is renamed, which marks the key too.
#[test]
fn a_constraint_of_a_repeats_call_operator_is_diverged() {
    let dir = scratch("attempt-names-call-operator");
    let first = "static_assert(L<1>{}(0) == 3);";
    let both = format!("static_assert(L<2>{{}}(0) == 3);\n{first}");
    for level in LEVELS {
        for (uses, diverged) in [(first, false), (&both, true)] {
            let text = after_attempts("template <class T> concept M = sizeof(T) == 4;", "", uses)
                .replace("[] { return 0; }", "[](auto x) requires M<decltype(x)> { return 3; }");
            let keys = keys_with(&dir, level, &text, "::operator()@");
            let good = matches!(&keys[..], [k] if k.starts_with("keys  key=sat:")
                && k.contains(" diverged ") == diverged);
            assert!(good, "{level} {uses}: {keys:#?}");
        }
    }
}

/// An argument beside the renamed one keeps the form the repeat wrote
/// (§18.14.13): the alias `Al`, not `B2`. The dump does not print spellings.
#[test]
fn an_argument_beside_a_renamed_one_keeps_its_sugar() {
    let dir = scratch("attempt-names-sugar");
    let text = after_attempts(
        "",
        "using Al = B2;
         template <class T, class U> using M = Num<sizeof(dc(T{}, U{}))>;",
        "static_assert(M<Al, L<2>>::v == 1);",
    );
    let file = dir.join("t.cpp");
    std::fs::write(&file, text).unwrap();
    for level in LEVELS {
        let target = "--target=x86_64-unknown-linux-gnu";
        let args = ["-std=c++20", target, level, "-fsyntax-only", file.to_str().unwrap()];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.written_ref_keys = true;
        let mut first = Vec::new();
        let report = run_front_end("kiln++", &args.map(str::to_owned), opts, |fe| {
            let refs = &fe.ast.written_refs;
            for (id, _) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias) {
                let Some(s) = refs.subst_spelling(id) else { continue };
                if let [a, _] = *fe.ast.types.args(s.args) {
                    let mut name = String::new();
                    kiln_ast::types::write_template_arg(&fe.ast.types, fe.ast, a, &mut name);
                    first.push((name, refs.subst_diverged(id)));
                }
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{level}: {report:?}");
        assert_eq!(first, [("Al".to_owned(), true)], "{level}");
    }
}

/// The key lines of a dump, without the marks that a PCH does not carry.
fn key_lines(dump: &str) -> Vec<&str> {
    dump.lines()
        .filter(|l| !l.contains(" discarded-only=") && !l.starts_with("census-discarded-only-"))
        .collect()
}

/// Compiles `text`, split after its `at`th `static_assert`, with the first
/// part as an included file, as a PCH and as a module, and compares.
fn routes(dir: &Path, level: &str, id: &str, text: &str, at: usize) -> Vec<String> {
    let dir = &dir.join(format!("{id}-{at}{level}"));
    std::fs::create_dir(dir).unwrap();
    let cut = text.match_indices("\nstatic_assert(").nth(at).unwrap().0;
    let end = cut + 1 + text[cut + 1..].find('\n').unwrap() + 1;
    let (head, rest) = text.split_at(end);
    std::fs::write(dir.join("p.h"), head).unwrap();
    std::fs::write(dir.join("m.cpp"), rest).unwrap();
    std::fs::write(
        dir.join("m.cppm"),
        format!("export module m;\nexport extern \"C++\" {{\n{head}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("u.cpp"), format!("import m;\n{rest}")).unwrap();

    let mut faults = Vec::new();
    let mut run = |route: &str, args: &[&str], dumps: bool| {
        let o = kiln(dir, level, &[&["-fkiln-written-ref-keys"], args].concat());
        if o.code != 0 || (dumps && !uncertified(&accounts(&o.stdout))) {
            faults.push(format!(
                "{id} {level} split {at}, {route}: exit {}, {:?}\n{}",
                o.code,
                accounts(&o.stdout),
                o.stderr
            ));
        }
        o
    };
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    let included = run("text", &[&dump[..], &["-include", "p.h", "m.cpp"]].concat(), true);
    let write = ["-fkiln-pch-snapshot=write", "-x", "c++-header", "p.h", "-o", "p.pch"];
    run("PCH build", &write, false);
    let load = ["-fkiln-pch-snapshot=load", "-include-pch", "p.pch", "m.cpp"];
    let pch = run("PCH", &[&dump[..], &load].concat(), true);
    for (name, image) in [("image", &["-fkiln-bmi-image"][..]), ("replay", &[])] {
        let pcm = format!("{name}.pcm");
        run(name, &[image, &["--precompile", "m.cppm", "-o", &pcm]].concat(), false);
        let file = format!("-fmodule-file=m={pcm}");
        run(name, &[&dump[..], image, &[&file, "u.cpp"]].concat(), true);
    }
    if key_lines(&included.stdout) != key_lines(&pch.stdout) {
        faults.push(format!("{id} {level} split {at}: the PCH's dump is not the text's"));
    }
    if !pch.stderr.contains("snapshot-timing: restore") {
        faults.push(format!("{id} {level} split {at}: the PCH was not restored"));
    }
    faults
}

/// Each program is split after the first attempt (the repeat comes after the
/// restore), after the repeat, and between the two uses of the shared name.
#[test]
fn a_shared_name_is_uncertified_on_every_route() {
    let dir = scratch("attempt-names-routes");
    let difference = |name| DIFFERENCES.iter().find(|d| d.name == name).unwrap();
    let kind = |name| *KINDS.iter().find(|k| k.0 == name).unwrap();
    let mut work = Vec::new();
    for level in LEVELS {
        for (tell, d, k, order) in [
            (Tell::Pair, "adl", "partial", Order::FirstThenOther),
            (Tell::Pair, "adl", "partial", Order::OtherThenFirst),
            (Tell::Compare, "empty", "sat", Order::FirstThenOther),
            (Tell::Compare, "empty", "sat", Order::OtherThenFirst),
            // The first attempt makes no such specialization: what stands
            // for the later ones is found again after a restore.
            (Tell::Explicit, "adl", "alias", Order::OtherThenFirst),
            (Tell::Explicit, "member", "alias", Order::OtherThenFirst),
            (Tell::Explicit, "size", "alias", Order::OtherThenFirst),
        ] {
            let text = program(tell, difference(d), kind(k), order, false);
            let id = format!("{tell:?}-{d}-{k}-{order:?}");
            work.extend((0..3).map(|at| (level, id.clone(), text.clone(), at)));
        }
    }
    each(&work, |(level, id, text, at)| routes(&dir, level, id, text, *at));
}
