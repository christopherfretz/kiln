//! WP-6888, reduced from a standard library header. Pin the charges of
//! §18.14.11 and §18.14.15 separately, including the places of skipped
//! operands. The reductions need no installed headers.
#![forbid(unsafe_code)]

mod scratch;

use scratch::scratch;
use std::path::Path;
use std::process::Command;

/// Keep the account and its evidence together under the exact key. In
/// particular a miss in a child must not satisfy a check of the caller.
fn check(source: &str, expected: &str) {
    let dir = scratch("library-constraint-keys");
    std::fs::write(dir.join("test.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let mut cmd = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
        let gcc = format!("/usr/lib/gcc/{}-linux-gnu/13", std::env::consts::ARCH);
        if Path::new(&gcc).is_dir() {
            cmd.arg(format!("--gcc-install-dir={gcc}"));
        }
        let output = cmd
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .arg(format!("-fclang-compat={level}"))
            .args([
                "-std=gnu++23",
                "-DNDEBUG",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "test.cpp",
            ])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "level {level}: {err}");
        let dump = String::from_utf8(output.stdout).unwrap();
        for block in expected.trim().split("\n\n") {
            let (key, answer) = block.split_once('\n').unwrap();
            let prefix = format!("keys  key={key} ");
            let found: Vec<_> = dump
                .lines()
                .filter_map(|line| line.strip_prefix(&prefix))
                .filter(|line| {
                    [
                        "rows=",
                        "skipped=",
                        "skipped-at=",
                        "unaccounted-",
                        "miss-at=",
                        "delegation=",
                        "place=unplaced",
                    ]
                    .iter()
                    .any(|p| line.starts_with(p))
                })
                .collect();
            assert_eq!(found.join("\n"), answer, "level {level}, {key}\n{dump}");
        }
    }
}

/// Only Iter also skips the right operand of a constraint.
#[test]
fn later_requirements_and_a_short_circuited_constraint() {
    check(
        r"template<class T, class U> concept Eq = requires(T t, U u) {
  t == u;
  t != u;
  u == t;
  u != t;
};
template<class T> concept Types = requires {
  typename T::a;
  typename T::b;
  typename T::c;
  typename T::d;
};
template<class T> concept Tag = __is_class(T);
template<class T> concept Iter = requires(T t) {
  *t;
  ++t;
  *t++;
} && Tag<T>;
static_assert(!Eq<int, char*>);
static_assert(!Types<unsigned long>);
static_assert(!Iter<unsigned long>);
",
        r"sat:Eq@1:36<int, char *>
rows=1 unaccounted=3 unsatisfied cert=0
skipped=3 unrecorded=0 text-only=1 through=0
skipped-at=3:5 reason=unknown after=2:3#1
skipped-at=4:5 reason=unknown after=2:3#1
skipped-at=5:5 reason=unknown after=2:3#1
unaccounted-silent=3:5 operator '!='
unaccounted-silent=4:5 operator '=='
unaccounted-silent=5:5 operator '!='

sat:Iter@14:27<unsigned long>
rows=1 unaccounted=4 unsatisfied cert=0
skipped=4 unrecorded=0 text-only=1 through=0
skipped-at=16:3 reason=unknown after=15:3#1
skipped-at=17:3 reason=unknown after=15:3#1
skipped-at=17:5 reason=unknown after=15:3#1
skipped-at=18:6 reason=conjunct-after-unsatisfied
unaccounted-silent=16:3 operator '++'
unaccounted-silent=17:5 operator '++'
unaccounted-silent=17:3 operator '*'

sat:Types@7:27<unsigned long>
rows=1 unaccounted=3 unsatisfied cert=0
skipped=3 unrecorded=0 text-only=1 through=0
skipped-at=10:15 reason=unknown after=8:3#1
skipped-at=11:15 reason=unknown after=8:3#1
skipped-at=9:15 reason=unknown after=8:3#1
unaccounted-silent=9:15 type 'b'
unaccounted-silent=10:15 type 'c'
unaccounted-silent=11:15 type 'd'",
    );
}

/// For int* the cast still counts, with no closed-type miss.
#[test]
fn parameters_in_the_rest_of_a_failed_call() {
    check(
        r"enum class E { e };
namespace N { void write(char*, double, E); void write(char*, float, E); }
template<class T> concept Write = requires(T t, char *p) {
  N::write(p, t, E::e);
};
template<class> struct Base {};
struct I : Base<int> {};
template<class T> concept Member = !requires(T t) {
  t.f(static_cast<T&&>(t));
};
static_assert(!Write<int>);
static_assert(Member<I*>);
static_assert(Member<int*>);
",
        r"sat:Member@8:27<I *>
rows=1 unaccounted=2 cert=0
skipped=1 unrecorded=0 text-only=0 through=0
skipped-at=9:19 reason=unknown after=9:3#1
unaccounted-misses=1
miss-at=8:27 reason=miss-in-key

sat:Member@8:27<int *>
rows=1 unaccounted=1 cert=0
skipped=1 unrecorded=0 text-only=1 through=0
skipped-at=9:19 reason=unknown after=9:3#1

sat:Write@3:27<int>
rows=1 unaccounted=1 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=1 through=0
skipped-at=4:15 reason=unknown after=4:3#1",
    );
}

/// The same two charges as Member<I*> above, here in an instantiated body.
#[test]
fn replaying_the_pointer_check_changes_its_place() {
    check(
        r"template<class> struct B {};
struct I : B<int> {};
template<class T> concept Member = !requires(T t) {
  t.f(static_cast<T&&>(t));
};
template<class T> auto f(T) { if constexpr (Member<T>) return 0; else return 1; }
int n = f((I*)nullptr);
",
        r"sat:Member@3:27<I *>
rows=1 unaccounted=2 cert=0
skipped=1 unrecorded=0 text-only=0 through=0
skipped-at=4:19 reason=unknown after=4:3#1
place=unplaced reason=unswept:spec-replay
unaccounted-misses=1
miss-at=3:27 reason=miss-in-key",
    );
}

/// I has a template base. Plain does not. P asks for the definition of Base<int> itself.
#[test]
fn a_template_base_and_an_unnamed_completion() {
    check(
        r"template<class> struct Base {};
struct I : Base<int> { using category = int; };
struct Plain {};
template<class T> concept Elem = requires { typename T::element; };
template<class T> concept Move = requires(T t) { move(t); };
static_assert(!Elem<I> && !Elem<Plain>);
static_assert(!Move<I&> && !Move<Plain&>);
template<class T> struct P {};
template<class T> requires requires { typename T::element; }
struct P<T> {};
P<Base<int>> p;
template<class T> concept Tag = __is_class(T);
template<class T> using Id = T;
template<class T> struct Q {};
template<class T> requires requires { typename Id<T>::tag; }
struct Q<T> {};
template<class T> requires (!requires { typename Id<T>::tag; }
    && requires { typename Id<T>::category; })
struct Q<T> {};
template<class T> requires (!requires { typename Id<T>::tag; }
    && !requires { typename Id<T>::category; }
    && Tag<T>)
struct Q<T> {};
Q<I> q;
template<class T> constexpr bool cls = __is_class(T);
template<class T> constexpr bool uni = __is_union(T);
template<class T> constexpr bool en = __is_enum(T);
template<class T> concept ClassOrEnum = cls<T> || uni<T> || en<T>;
static_assert(ClassOrEnum<I>);
",
        r"sat:Elem@4:27<I>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=4:27 reason=miss-in-key

sat:Elem@4:27<Plain>
rows=1 unaccounted=0 unsatisfied cert=1

sat:Move@5:27<I &>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=5:27 reason=miss-in-key

sat:Move@5:27<Plain &>
rows=1 unaccounted=0 unsatisfied cert=1

sat:P@10:8@10:8<Base<int>>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=10:8 reason=miss-in-key

sat:Q@16:8@16:8<I>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=16:8 reason=miss-in-key

sat:Q@19:8@19:8<I>
rows=2 unaccounted=1 cert=0
unaccounted-misses=1
miss-at=19:8 reason=miss-in-key

sat:Q@23:8@23:8<I>
rows=2 unaccounted=2 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=0 through=0
skipped-at=22:8 reason=conjunct-after-unsatisfied
unaccounted-misses=1
miss-at=23:8 reason=miss-in-key

sat:ClassOrEnum@28:27<I>
rows=0 unaccounted=3 cert=0
skipped=2 unrecorded=0 text-only=0 through=0
skipped-at=28:51 reason=disjunct-after-satisfied
skipped-at=28:61 reason=disjunct-after-satisfied
unaccounted-misses=1
miss-at=28:27 reason=miss-in-key",
    );
}

/// Completing Wrap and reading the bases of its argument leave different evidence.
#[test]
fn a_read_of_a_class_definition_and_an_adl_base() {
    check(
        r"template<class> struct B {};
template<int> struct Count {};
template<class T> struct WithBase : Count<1> { int a[sizeof(B<T>)]; };
template<class T> struct Wrap {};
template<class T> concept Elem = requires { typename T::element; };
template<class T> concept Move = requires(T t) { move(static_cast<T&&>(t)); };
static_assert(sizeof(WithBase<int>) > 0);
static_assert(!Elem<WithBase<int>>);
static_assert(!Move<Wrap<WithBase<int>>&>);
static_assert(!Move<Wrap<int>&>);
namespace N { void write(double); void write(float); }
template<class T> concept Write = requires(T t) { N::write(t); };
static_assert(!Write<B<int>>);
",
        r"sat:Elem@5:27<WithBase<int>>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=5:34 reason=miss-in-constraint
miss-at=5:45 reason=miss-in-requirement

sat:Move@6:27<Wrap<WithBase<int>> &>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=6:34 reason=miss-in-constraint
miss-at=6:50 reason=miss-in-requirement

sat:Move@6:27<Wrap<int> &>
rows=1 unaccounted=1 unsatisfied cert=0
unaccounted-misses=1
miss-at=6:27 reason=miss-in-key

sat:Write@12:27<B<int>>
rows=1 unaccounted=2 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=0 through=0
skipped-at=12:60 reason=unknown after=12:51#1
unaccounted-misses=1
miss-at=12:27 reason=miss-in-key",
    );
}

/// Both checks skip the disjunct. Only A supplies a candidate with a charged signature.
#[test]
fn a_deduced_signature_has_one_miss_with_two_places() {
    check(
        r"template<class> struct B {};
template<bool> struct Gate { using type = void; };
template<class T> using Enable = typename Gate<(sizeof(B<T>) > 0)>::type;
namespace A { struct I {}; template<class T> Enable<T> swap(T&, T&); }
struct Plain {};
namespace N {
template<class T> void swap(T&, T&) = delete;
template<class T> using Id = T;
template<class T> concept Tag = __is_class(T);
template<class T, class U> concept Swap = (Tag<T> || Tag<Id<U>>)
  && requires(T t, U u) { swap(t, u); };
static_assert(!Swap<A::I, A::I>);
static_assert(!Swap<Plain, Plain>);
}
",
        r"alias:Enable@3:25<A::I>
rows=1 unaccounted=1 cert=0
unaccounted-misses=1
miss-at=3:49 reason=miss-in-value

sat:N::Swap@10:36<A::I, A::I>
rows=1 unaccounted=2 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=0 through=0
skipped-at=10:54 reason=unknown
delegation=alias:Enable@3:25<A::I>
unaccounted-misses=1
miss-at=11:6 reason=miss-in-constraint
miss-at=11:27 reason=miss-in-requirement

sat:N::Swap@10:36<Plain, Plain>
rows=1 unaccounted=1 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=1 through=0
skipped-at=10:54 reason=unknown",
    );
}
