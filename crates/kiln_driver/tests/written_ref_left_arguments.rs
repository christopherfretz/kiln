//! The arguments of a call that failed in a constraint (spec/ast.md
//! §18.14.15, "A call without a class", WP-6247). They do not count when no
//! class can take part in the failure, by a closed list; every other argument
//! counts. In each program of `WITH_A_CLASS` one of g++ 13, 14, 16.1, clang 19
//! and 22 completes a specialization of `X`, seen by the friend in it, or
//! gives another answer with `-DB`, and the key has to count; the programs in
//! which none does are marked.

#![forbid(unsafe_code)]

mod scratch;
mod toolchain;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const COMMON: &str = "\
struct Tag {};
template <class T> struct X { T *p;
#ifdef B
  friend int flag(Tag) { return 0; }
#endif
  enum E { a };
};
template <class T> struct Y { using type = T; };
template <class T> struct Z { enum E { a }; };
template <class T> using Same = T;
enum class E { a };
struct K { enum E { a }; static int v; };
extern X<int> &r;
extern X<int> *q;
extern char *str;
extern int num;
extern int open[];
using Open = int[];
extern Open open2;
enum O : int;
extern O opaque;
extern int (*bound)[2];
struct P0 { char *p; E e;
  friend bool operator==(const P0 &, const P0 &) = default;
  explicit operator bool() const noexcept { return p; } };
struct [[nodiscard]] alignas(16) P1 { int a : 3; int b = 1; const char *c[2];
  template <class T> operator Y<T>() const; using In = X<int>; static X<int> s; };
struct Q0 { Y<int> y; };
struct Q1 { X<int> *p; };
struct Q2 : P0 {};
struct Q3 { char *p; virtual void g(); };
struct Q4 { char *p; Q4(char *); };
struct Q5 { char *p; template <class T> Q5(T, Y<T>); };
struct Q6 { char *p; ~Q6(); };
struct Q7 { P0 p; };
struct Q8 { int (&r)[]; };
struct Q9 { union { char *p; int e; }; };
template <class T> struct QT { char *p; };
template <> struct QT<char> { char *p; };
template <class T> struct Out { struct In { char *p; }; };
struct Later;
template <class T> extern int var;
namespace n {
int f(char *, float);
int f(char *, double);
int h(...);
int f3(char *, float);
template <class T> int f3(T, int, int, int = 0);
int f2(char *, float);
template <class T> int f2(T, int);
int fd(char *, float);
template <class T> int fd(T, int, int = 0);
int fv(char *, float);
template <class T> int fv(T *, T, ...);
int fp(char *, float);
template <class T, class... R> int fp(T *, T, R...);
template <class T> int g(T, float);
int e(char *, E);
int e(char *, E *);
int ce(char *, Z<int>::E);
int ce(char *, float);
int cp(char *, X<int> *);
int cp(char *, float);
int cr(char *, float &);
int cr(char *, const double (&)[2]);
int cr(char *, decltype(nullptr) *);
int cr(char *, void *) = delete;
int mp(char *, int K::*);
int mp(char *, float);
int fn(char *, int (*)(int));
int fn(char *, float);
int z1(char *, float);
template <class T> int z1(Y<T>, int, int, int);
int z2(char *, float);
template <class T> int z2(const Y<T> &);
int z3(char *, float);
template <class T> int z3(int, int, Y<T> *);
int z4(char *, float);
template <class T> int z4(T *, const T &, T &&, Y<int>);
int z5(char *, float);
template <class T> int z5(Same<T> *);
X<int> c1(char *);
X<int> c1(double *);
__attribute__((visibility(\"default\"), nothrow)) X<int> c2(char *);
X<int> c2(double *);
X<int> d1(int *) = delete;
int d1(char *);
X<int> d2(int *, ...) = delete;
int d2(char *);
const X<int> d3(void *) = delete;
int d3(char *);
int d4(int *) = delete;
void d4(char *) = delete;
int d5(char *, float);
X<int> d5(int *) = delete;
X<int> a1(int *) __attribute__((enable_if(false, \"\")));
int a1(char *);
X<int> a2(int *) __attribute__((diagnose_if(true, \"\", \"error\")));
int a2(char *);
__attribute__((unavailable)) X<int> a3(int *);
int a3(char *);
X<int> s1(int *, char *);
int s1(int, int);
X<int> s2(int *, wchar_t *);
int s2(int, int);
X<int> s3(int *, char8_t *);
int s3(int, int);
X<int> s4(int *, char16_t *);
int s4(int, int);
X<int> s5(int *, char32_t *);
int s5(int, int);
X<int> o1(int, int, int);
int o1(char *, float);
P0 p0(char *);
const P0 p0(double *);
P0 p2(char *, int) = delete;
P0 p2(double *, int);
P1 p1(char *);
Q0 q0(char *);
Q1 q1(char *);
Q2 q2(char *);
Q3 q3(char *);
Q4 q4(char *);
Q5 q5(char *);
Q6 q6(char *);
Q7 q7(char *);
Q8 q8(char *);
Q9 q9(char *);
QT<int> qt(char *);
QT<char> qs(char *);
Out<int>::In qo(char *);
P0 &qr(char *);
Later ql(char *);
Later ql(double *);
struct Fr { friend P0 qf(char *); friend Fr qg(char *); };
P0 qf(char *);
Fr qg(char *);
int b1(char *, int (*)[]);
int b2(char *, int (**)[]);
int b3(char *, int (&)[]);
int b4(char *, int (*)[2]);
K qk(char *);
// With one candidate only, a call counts for another reason.
int p1(double *);
int q0(double *);
int q1(double *);
int q2(double *);
int q3(double *);
int q4(double *);
int q5(double *);
int q6(double *);
int q7(double *);
int q8(double *);
int q9(double *);
int qt(double *);
int qs(double *);
int qo(double *);
int qr(double *);
int qf(double *);
int qg(double *);
int qk(double *);
int b1(double *, float);
int b2(double *, float);
int b3(double *, float);
int b4(double *, float);
int m1(char *, int);
int m1(double *);
int m2(char *);
int m2(char *, int, ...);
struct M { static int s(float); static int s(double); template <class T> static int t(T, float, int); };
}
namespace u { using n::f; using n::f2; }
struct Later { char *p; };
int f(char *, float);
int f(char *, double);
template <class T, class U> concept Same2 = __is_same(T, U);
";

/// What the dump says of a key: its account, its certificate, and the words
/// of the places it left out.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    unaccounted: String,
    cert: bool,
    words: Vec<String>,
}

/// A place that counts.
const COUNTS: (bool, &[&str]) = (false, &["unknown"]);
/// A place that does not count, and the nested requirement around it.
const COUNT_OUTER: (bool, &[&str]) = (false, &["unknown", "parameter-only"]);
/// A place that is listed and does not count.
const LISTED: (bool, &[&str]) = (true, &["parameter-only"]);
/// Nothing was left out.
const NONE: (bool, &[&str]) = (true, &[]);

/// A concept over `T` and `U`, its arguments, and what its key says.
type Form = (&'static str, &'static str, (bool, &'static [&'static str]));

/// `T` is no class: there is no member to look up, and the arguments are
/// left out.
const NO_SUCH_MEMBER: &[Form] = &[
    ("requires(T &&t, U &&u) { static_cast<T &&>(t).foo(u); }", "int *, char", LISTED),
    ("requires(T &&t, U &&u) { (static_cast<T &&>((t))).foo((u)); }", "int *, char", LISTED),
    ("requires(T &&t, U &&u) { static_cast<T &&>(t) += static_cast<U &&>(u); }", "E, int", NONE),
    ("requires(T t, U u) { t.foo(6, u, u); }", "int *, int **", LISTED),
    ("requires(T t, U u) { t.operator<=>(u); }", "int, int", LISTED),
    ("requires(T t, U u) { { t.foo(u) }; }", "int *, int", LISTED),
    ("requires(T t, U u) { { t.foo(u) } noexcept; }", "int *, int", LISTED),
    ("requires(T t, U u) { t; t.foo(u); }", "int *, int", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, int *", LISTED),
    ("requires(T t, U &&u) { t.foo((static_cast<U &&>((u)))); }", "int *, int *", LISTED),
    ("requires(T t, U u) { t.foo(static_cast<U &>(u)); }", "int *, int **", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, int *&", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int, const double", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, E", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "E, decltype(nullptr)", LISTED),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int, int (&)[2]", LISTED),
    ("requires(T t, const U *const &u) { t.foo(u); }", "int *, int", LISTED),
    (
        "requires(U u, char *p) { u.foo(u, p, num, str, 1.5, 'a', nullptr, true); }",
        "int, int",
        LISTED,
    ),
    // The type of such a name can change: a later declaration gives a bound
    // or the enumerators.
    ("requires(T t, U u) { t.foo(u, open); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, open2); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, opaque); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "int *, O", COUNTS),
    // A string literal: g++ converts it to a pointer to plain characters.
    ("requires(T t, U u) { t.foo(u, \"a\"); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, (u\"a\")); }", "int *, int", COUNTS),
    // The type names a class.
    ("requires(T t, U u) { t.foo(u); }", "int *, X<int>", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "int *, X<int> *", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "X<int> *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "int *, int X<int>::*", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "int *, X<int>::E", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "int *, void (*)(X<int>)", COUNTS),
    ("requires(T t, U u) { t.foo(u); }", "int *, int (*)(int)", COUNTS),
    ("requires(T t, X<U> &u) { t.foo(u); }", "int *, int", COUNTS),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int>", COUNTS),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int> &", COUNTS),
    ("requires(T t, U &&u) { t.foo(static_cast<U &&>(u)); }", "int *, X<int> *", COUNTS),
    ("requires(T t, U u) { t.foo(u, r); }", "int *, int", COUNTS),
    // Another expression than those of the list.
    ("requires(T t, U u) { t.foo(sizeof(u)); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, sizeof(u)); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(U()); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo((U)u); }", "int *, int *", COUNTS),
    ("requires(T t, U u) { t.foo(static_cast<U>(u)); }", "int *, int *", COUNTS),
    ("requires(T t, U u) { t.foo(static_cast<Same<U> &>(u)); }", "int *, int *", COUNTS),
    ("requires(T t, U u) { t.foo(static_cast<const U &>(u)); }", "int *, int *", COUNTS),
    ("requires(T t, U u) { t.foo(__builtin_choose_expr(1, u, X<U>())); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, K::v); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, var<int>); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u, -1); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo({u}); }", "int *, int", COUNTS),
    // The name called holds a type, or is no member of the object itself.
    ("requires(T t, U u) { t->foo(u); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.X<U>::foo(u); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.template foo<X<U>>(u); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.operator X<U>(u); }", "int *, int", COUNTS),
    ("requires(T t, U u) { (*t).foo(u); }", "int *, int", COUNTS),
    // Not a call that is the whole last requirement.
    ("requires(T t, U u) { { t.foo(u) } -> Same2<int>; }", "int *, int", COUNTS),
    ("requires(U u) { requires requires(T t) { t.foo(u); }; }", "int *, int", COUNT_OUTER),
    ("requires(T t, U u) { t.foo(u); sizeof(X<U>); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u); t.foo(u); }", "int *, int", COUNTS),
    ("requires(T t, U u) { t.foo(u), sizeof(X<U>); }", "int *, int", COUNTS),
    ("requires(T t, U u) { sizeof(t.foo(u)) + sizeof(X<U>); }", "int *, int", COUNTS),
];

/// Candidates were found and none fits: every argument was substituted
/// before that, and nothing is listed when no class can take part.
const NO_CANDIDATE_FITS: &[Form] = &[
    ("requires(T t, U u) { n::f(u, t); }", "int *, char *", NONE),
    ("requires(T t, U u) { u::f(u, t); }", "int *, char *", NONE),
    ("requires(T t, char *p) { n::f(p, (static_cast<T &>(t))); }", "int *, int", NONE),
    ("requires(T t, U u) { n::f(str, t); }", "int *, int", NONE),
    ("requires(T t, U u) { n::f(u, t, 6, nullptr, num); }", "int *, char *", NONE),
    ("requires(T t, U u) { n::e(u, t); }", "int *, char *", NONE),
    ("requires(T t, U u) { n::f(t, u); }", "int, E", NONE),
    ("requires(T t, U u) { n::cr(u, t); }", "int, char *", NONE),
    ("requires(T t, U u) { (n::f(u, t)); }", "int *, char *", NONE),
    ("requires(T t, U u) { { n::f(u, t) }; }", "int *, char *", NONE),
    ("requires(T t, U u) { { n::f(u, t) } noexcept; }", "int *, char *", NONE),
    // The class returned is complete and names no other class, so nothing is
    // completed when another compiler chooses the function.
    ("requires(T t) { n::p0(t); }", "int *, int", NONE),
    ("requires(T t) { n::p2(t, 1); }", "int *, int", NONE),
    ("requires(T t) { n::p1(t); }", "int *, int", NONE),
    ("requires(T t) { { n::p1(t) } noexcept; }", "int *, int", NONE),
    ("requires(T t) { n::qk(t); }", "int *, int", NONE),
    // A twin for each word of that: a member of class type or of a type that
    // names one, a base, a virtual function, a constructor (also a template),
    // a destructor, a member of the plain class, an array without a bound, an
    // anonymous union.
    ("requires(T t) { n::q0(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q1(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q2(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q3(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q4(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q5(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q6(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q7(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q8(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::q9(t); }", "int *, int", COUNTS),
    // A specialization, an explicit one, a member of a template, a reference.
    ("requires(T t) { n::qt(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::qs(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::qo(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::qr(t); }", "int *, int", COUNTS),
    // Not complete where the function is declared: later, never, or in the
    // class itself.
    ("requires(T t) { n::ql(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::qf(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::qg(t); }", "int *, int", COUNTS),
    // A specialization is returned. The compilers do not agree on every
    // conversion, so another one can choose the function.
    ("requires(T t) { n::c1(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::c2(t); }", "int *, int", COUNTS),
    // It cannot take that many arguments, or it has too many parameters.
    ("requires(T t) { n::d5(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::o1(t, 1); }", "int *, int", COUNTS),
    // An array without a bound, anywhere in a type of a parameter.
    ("requires(T t) { n::b1(t, bound); }", "int *, int", COUNTS),
    ("requires(T t) { n::b2(t, &bound); }", "int *, int", COUNTS),
    ("requires(T t) { n::b3(t, *bound); }", "int *, int", COUNTS),
    ("requires(T t) { n::b2(t, 1); }", "int *, int", COUNTS),
    ("requires(T t) { n::b4(t, bound); }", "int *, int", NONE),
    ("requires(T t, U u) { n::b4(t, u); }", "int *, int (*)[]", COUNTS),
    // Deleted functions that return no class, or take another number.
    ("requires(T t) { n::d4(t); }", "int *, int", NONE),
    ("requires(T t) { n::d5(t, 1); }", "int *, int", NONE),
    // The function chosen is deleted or unavailable, or an attribute that
    // g++ does not know takes it out. It returns a class.
    ("requires(T t) { n::d1(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::d2(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::d2(t, 1, 2); }", "int *, int", COUNTS),
    ("requires(T t) { n::d3(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::a1(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::a2(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::a3(t); }", "int *, int", COUNTS),
    // A later declaration can give a parameter more a default argument.
    ("requires(T t) { n::m1(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::m2(t); }", "int *, int", COUNTS),
    ("requires(T t) { n::m2(t, 1); }", "int *, int", NONE),
    ("requires(T t) { n::m2(t, 1, 1); }", "int *, int", NONE),
    ("requires(T t) { n::f(t, open); }", "int *, int", COUNTS),
    ("requires(T t) { n::f(t, open2); }", "int *, int", COUNTS),
    ("requires(T t) { n::f(t, opaque); }", "int *, int", COUNTS),
    // A string literal: g++ chooses the function and completes its class.
    ("requires(T t) { n::s1(t, \"a\"); }", "int *, int", COUNTS),
    ("requires(T t) { n::s2(t, L\"a\"); }", "int *, int", COUNTS),
    ("requires(T t) { n::s3(t, u8\"a\"); }", "int *, int", COUNTS),
    ("requires(T t) { n::s4(t, u\"a\"); }", "int *, int", COUNTS),
    ("requires(T t) { n::s5(t, (U\"a\")); }", "int *, int", COUNTS),
    ("requires(T t) { n::f(t, \"a\"); }", "int *, int", COUNTS),
    // Not the whole last requirement.
    ("requires(T t, U u) { { n::f(u, t) } -> Same2<int>; }", "int *, char *", COUNTS),
    ("requires(T t, U u) { num ? n::f(u, t) : 1; }", "int *, char *", COUNTS),
    ("requires(T t, U u) { static_cast<int>(n::f(u, t)); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::f(u, t); num; }", "int *, char *", COUNTS),
    // A template among the candidates, also one out by the number of the
    // arguments: g++ 13 deduces before it counts them.
    ("requires(T t, U u) { n::f3(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::f3(u, t, t, t, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::f2(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { u::f2(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::g(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::g<U>(u, t, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::z1(u, t); }", "int *, X<int>", COUNTS),
    // A class member, or a parameter that names a class.
    ("requires(T t, U u) { n::M::s(t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::M::t(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::ce(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::cp(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::mp(u, t); }", "int *, char *", COUNTS),
    ("requires(T t, U u) { n::fn(u, t); }", "int *, char *", COUNTS),
    // An argument that names one, or another expression than those listed.
    ("requires(T t, U u) { n::f(u, t); }", "X<int>, char *", COUNTS),
    ("requires(T t, U u) { n::f(u, t); }", "X<int> *, char *", COUNTS),
    ("requires(T t, U u) { n::f(u, t); }", "X<int>::E, char *", COUNTS),
    ("requires(T t, U u) { ::n::f(u, sizeof(X<T>), t); }", "int *, char *", COUNTS),
    // The failure is another one.
    ("requires(T t, U u) { T::f(u, sizeof(X<U>)); }", "int *, char *", COUNTS),
    (
        "requires(T t, U u) { n::f(u, sizeof(typename T::x), sizeof(X<U>)); }",
        "int *, char *",
        COUNTS,
    ),
    ("requires(T t, U u) { n::f(u, t); sizeof(X<U>); }", "int *, char *", COUNTS),
    // Not in this list: an unqualified name (WP-6350).
    ("requires(T t, U u) { f(u, t); }", "int *, char *", NONE),
];

/// The name of an enumerator. A concept that comes from a module charges it
/// for a reason of its own (WP-6523), so these stand in the text of the unit.
const ENUMERATORS: &[Form] = &[
    ("requires(T t, U u) { t.foo(u, E::a); }", "int *, int", LISTED),
    ("requires(T t, U u) { n::f(u, t, E::a); }", "int *, char *", NONE),
];

/// What a program adds to [`COMMON`], and the template whose key has to
/// count. Most of these read `cert=1` in an earlier form of the rule, which
/// asked only whether kiln had substituted the argument or whether it was a
/// parameter.
const WITH_A_CLASS: &[(&str, &str)] = &[
    // clang converts the arguments behind the first that does not fit.
    (
        "template <class T, class U> concept C = requires(T t, U u) { n::f(t, u); };
      constexpr bool c = C<int, X<int>>;",
        "C",
    ),
    // `r` is not dependent. clang converts it.
    (
        "template <class T> concept C = requires(T t) { n::f(t, r); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // The member was found: overload resolution, deduction, constraints.
    (
        "struct L { int foo(float, char *); int foo(float, float); };
      template <class T, class U> concept C = requires(T t, U u, int *p) { t.foo(p, u); };
      constexpr bool c = C<L, X<int>>;",
        "C",
    ),
    (
        "struct L { static int foo(float, char *); static int foo(float, float); };
      template <class T, class U> concept C = requires(T t, U u, int *p) { t.foo(p, u); };
      constexpr bool c = C<L, X<int>>;",
        "C",
    ),
    (
        "struct L { template <class V> int foo(Y<V>, int, int); };
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u); };
      constexpr bool c = C<L, X<int>>;",
        "C",
    ),
    (
        "struct L { template <class V> requires (sizeof(V) > 100) typename X<V>::E foo(V); };
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u); };
      constexpr bool c = C<L, int>;",
        "C",
    ),
    // No compiler here completes a class for these four. They count because
    // the list is closed.
    (
        "struct L { private: int foo(int); };
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u); };
      constexpr bool c = C<L, int>;",
        "C",
    ),
    (
        "struct L { int foo; };
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u); };
      constexpr bool c = C<L, int>;",
        "C",
    ),
    (
        "struct L { int foo(int) = delete; };
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u); };
      constexpr bool c = C<L, int>;",
        "C",
    ),
    (
        "struct P { int foo(int); }; struct Q { int foo(int); }; struct L : P, Q {};
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u); };
      constexpr bool c = C<L, int>;",
        "C",
    ),
    // An argument beside a plain one names a class of the enclosing template.
    (
        "template <class S> struct H { using In = X<S>;
        template <class T, class U> requires (requires(T t, U u) { t.foo(u, sizeof(In)); })
        static int ff(T, U);
        template <class T, class U> static int ff(T, U, ...); };
      constexpr int z = sizeof(H<int>::ff(static_cast<int *>(nullptr), 0));",
        "H<int>::ff",
    ),
    (
        "template <class S> struct H { using In = X<S>;
        template <class T, class U> requires (requires(T t, U u) { t.foo(u, In()); })
        static int ff(T, U);
        template <class T, class U> static int ff(T, U, ...); };
      constexpr int z = sizeof(H<int>::ff(static_cast<int *>(nullptr), 0));",
        "H<int>::ff",
    ),
    (
        "template <class S> struct H { using In = X<S>;
        template <class T, class U> requires (requires(T t, U u) { t.foo(u, noexcept(In())); })
        static int ff(T, U);
        template <class T, class U> static int ff(T, U, ...); };
      constexpr int z = sizeof(H<int>::ff(static_cast<int *>(nullptr), 0));",
        "H<int>::ff",
    ),
    (
        "template <class S> struct H { struct In { X<S> x; };
        template <class T, class U> requires (requires(T t, U u) { t.foo(u, sizeof(In)); })
        static int ff(T, U);
        template <class T, class U> static int ff(T, U, ...); };
      constexpr int z = sizeof(H<int>::ff(static_cast<int *>(nullptr), 0));",
        "H<int>::ff",
    ),
    (
        "template <class S> struct H { template <class V> using In = X<S>;
        template <class T, class U> requires (requires(T t, U u) { t.foo(u, sizeof(In<int>)); })
        static int ff(T, U);
        template <class T, class U> static int ff(T, U, ...); };
      constexpr int z = sizeof(H<int>::ff(static_cast<int *>(nullptr), 0));",
        "H<int>::ff",
    ),
    // The parameter of the enclosing template has the same index as `T`.
    (
        "template <class S> struct H {
        template <class T> requires (requires(T t, S &&u) { t.foo(static_cast<S &&>(u)); })
        static int ff(T);
        template <class T> static int ff(T, ...); };
      constexpr int z = sizeof(H<X<int>>::ff(static_cast<int *>(nullptr)));",
        "H<X<int>>::ff",
    ),
    // A macro writes the argument.
    (
        "#define SZ(a) sizeof(a)
      template <class T, class U> concept C = requires(T t, U u) { t.foo(u, SZ(X<U>)); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    (
        "#define SZ(a) sizeof(a)
      template <class T, class U> concept C = requires(T t, U u) { t.foo(SZ(X<U>), u); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    // The class of a candidate's parameter has a constructor template.
    (
        "struct L { template <class V> requires (sizeof(V) > 100)
        L(V, typename X<V>::E * = nullptr); };
      namespace n { int k(L, char *); int k(L, float); }
      template <class T, class U> concept C = requires(T t, U u) { n::k(u, t); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    // The conversion function of a lambda is deduced.
    (
        "template <class T, class U> concept C = requires(T t) {
        n::f([]<class V = X<U>, int = sizeof(V)>() {}, t); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    // Two arguments in one place of the text.
    (
        "template <class T, class... U> concept C =
        requires(T t, U &&...u) { n::f(t, static_cast<U &&>(u)...); };
      constexpr bool c = C<int *, X<int>>;",
        "C",
    ),
    // The operands of an argument name a class, and its type does not.
    (
        "template <class T, class U> concept C = requires(T t, U &u) { n::f(t, ((void)u, 1)); };
      constexpr bool c = C<int *, X<int>>;",
        "C",
    ),
    (
        "template <class T, class U> concept C =
        requires(T t, U &u) { n::f(t, u.*(int U::*)nullptr); };
      constexpr bool c = C<int *, X<int>>;",
        "C",
    ),
    (
        "template <class T, class U> concept C =
        requires(T t, U &u) { n::f(static_cast<U &>(u), t, 1); };
      constexpr bool c = C<int *, X<int>>;",
        "C",
    ),
    (
        "template <class T> concept C = requires(T t) { n::f(t, ((void)r, 1)); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // Beside the failed call stands an operand in which kiln sees no template
    // parameter: a macro writes it, or it names none. g++ goes on into it.
    (
        "#define SZ(a) sizeof(a)
      template <class T, class U> concept C = requires(T t) { num ? n::f(t, 1) : SZ(X<U>); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    (
        "#define SZ(a) sizeof(a)
      template <class T, class U> concept C = requires(T t) { num ? SZ(X<U>) : n::f(t, 1); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    (
        "#define SZ(a) sizeof(a)
      template <class T, class U> concept C = requires(T t) { n::h(n::f(t, 1), SZ(X<U>)); };
      constexpr bool c = C<int *, int>;",
        "C",
    ),
    (
        "template <class T> concept C = requires(T t) { num ? n::f(t, 1) : ((void)r, 1); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "template <class T> concept C = requires(T t) { n::h(n::f(t, 1), ((void)r, 1)); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "template <class T> concept C =
        requires(T t) { static_cast<int>(n::f(t, 1)) + ((void)r, 1); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // The deleted function that is chosen returns a class: clang completes it.
    (
        "namespace n { X<int> d(int *) = delete; int d(char *); }
      template <class T> concept C = requires(T t) { n::d(t); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // g++ does not know the attribute, chooses the function and completes the
    // class it returns.
    (
        "namespace n { X<int> d(int *) __attribute__((enable_if(false, \"\"))); int d(char *); }
      template <class T> concept C = requires(T t) { n::d(t); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // g++ converts a string literal of each kind to a pointer to plain
    // characters, chooses the function and completes the class it returns.
    (
        "namespace n { X<int> d(int *, char *); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, \"a\"); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "namespace n { X<int> d(int *, char8_t *); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, u8\"a\"); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "namespace n { X<int> d(int *, char16_t *); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, u\"a\"); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "namespace n { X<int> d(int *, char32_t *); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, U\"a\"); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // g++ converts a pointer to an array to one to an array without a bound,
    // also behind another pointer.
    (
        "extern int (**ar)[2]; namespace n { X<int> d(int *, int (**)[]); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, ar); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "extern int (*ar)[2]; namespace n { X<int> d(int *, int (*&)[]); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, ar); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // Both functions fit. g++ ranks one of them higher, chooses it and
    // completes the class it returns; clang and kiln find the call ambiguous.
    (
        "namespace n { int d(int *, const volatile int *); X<int> d(int *, const int *const &); }
      template <class T> concept C = requires(T t, int *u) { n::d(t, u); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "namespace n { X<int> d(int *, const int *); int d(int *, const int *&&); }
      template <class T> concept C = requires(T t, int *&&u) { n::d(t, static_cast<int *&&>(u)); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "extern int *ar[2]; namespace n { X<int> d(int *, const int *const (&)[2]); int d(int *, const int *const *); }
      template <class T> concept C = requires(T t) { n::d(t, ar); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "extern int ar[2]; namespace n { int d(int *, const int (&)[]); X<int> d(int *, const int (&)[2]); }
      template <class T> concept C = requires(T t) { n::d(t, ar); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // The same, and the class returned has a member or a base whose destructor
    // has an exception specification: g++ instantiates it.
    (
        "template <class T> struct V { ~V() noexcept(sizeof(X<T>) > 0); };
      struct R { V<int> m; }; extern int (**ar)[2];
      namespace n { R d(int *, int (**)[]); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, ar); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    (
        "template <class T> struct V { ~V() noexcept(sizeof(X<T>) > 0); };
      struct R : V<int> {}; extern int (**ar)[2];
      namespace n { R d(int *, int (**)[]); int d(int, int); }
      template <class T> concept C = requires(T t) { n::d(t, ar); };
      constexpr bool c = C<int *>;",
        "C",
    ),
    // No class here, but g++ sees the later declaration and the constraint
    // becomes true.
    (
        "namespace n { int d(char *, int); int d(double *, int); }
      template <class T> concept C = requires(T t) { n::d(t); };
#ifdef B
      namespace n { int d(char *, int = 1); }
#endif
      constexpr bool c = C<char *>;",
        "C",
    ),
    (
        "extern int ar[]; namespace n { int d(int (&)[3], int); int d(char *, int); }
      template <class T, class U> concept C = requires(T t, U u) { n::d(ar, t); };
#ifdef B
      extern int ar[3];
#endif
      constexpr bool c = C<int, int>;",
        "C",
    ),
    // The object is a parameter of the function, not of a requires-expression.
    // No compiler here completes a class. It counts because the list is closed.
    (
        "template <class T, class U> int ff(T t, U u) requires requires { t.foo(u); };
      template <class T> char ff(T, ...);
      constexpr int z = sizeof(ff(1, 2));",
        "ff",
    ),
    // Not false: g++ completes the class where the concept is defined, which
    // is in no key. It counts because the list is closed.
    (
        "template <class T> concept C =
        requires(T t) { n::f(t, r.*(int X<int>::*)nullptr); };
      constexpr bool c = C<int *>;",
        "C",
    ),
];

fn kiln(dir: &Path, level: u32, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-std=c++20"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// What the dump says of the one key of concept `name`.
fn said(dump: &str, name: &str) -> Said {
    let of = format!("keys  key=sat:{name}@");
    let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with(&of)).collect();
    let word =
        |l: &str, w: &str| l.rsplit_once(w).map(|(_, v)| v.split(' ').next().unwrap().to_owned());
    let account: Vec<&&str> = lines.iter().filter(|l| l.contains(" cert=")).collect();
    assert_eq!(account.len(), 1, "{name}: {lines:?}");
    Said {
        unaccounted: word(account[0], " unaccounted=").unwrap(),
        cert: word(account[0], " cert=").unwrap() == "1",
        words: lines
            .iter()
            .filter(|l| l.contains(" skipped-at="))
            .map(|l| word(l, " reason=").unwrap())
            .collect(),
    }
}

fn unit(forms: &[Form]) -> (String, String) {
    let mut concepts = COMMON.to_owned();
    let mut uses = String::new();
    for (i, (body, args, _)) in forms.iter().enumerate() {
        writeln!(concepts, "template <class T, class U> concept C{i} = {body};").unwrap();
        writeln!(uses, "static_assert(!C{i}<{args}>);").unwrap();
    }
    (concepts, uses)
}

fn check(dump: &str, forms: &[Form], tag: &str) {
    for (i, (body, args, (cert, words))) in forms.iter().enumerate() {
        let is = said(dump, &format!("C{i}"));
        let tag = format!("{tag}: <{args}> {body}: {is:?}");
        assert_eq!(
            (is.cert, is.words.iter().map(String::as_str).collect::<Vec<_>>().as_slice()),
            (*cert, *words),
            "{tag}"
        );
        assert_eq!(is.unaccounted == "0", *cert, "{tag}");
    }
    assert!(!dump.contains("later-requirement"), "{tag}");
}

/// Each form by itself, in the text of the unit.
#[test]
fn one_form_at_a_time() {
    for (tag, forms) in
        [("member", NO_SUCH_MEMBER), ("fits", NO_CANDIDATE_FITS), ("enumerator", ENUMERATORS)]
    {
        for level in [19, 22] {
            for (i, &form) in forms.iter().enumerate() {
                let dir = scratch(&format!("left-{tag}-{level}-{i}"));
                let (concepts, uses) = unit(&[form]);
                fs::write(dir.join("u.cpp"), concepts + &uses).unwrap();
                let dump = kiln(&dir, level, &[&DUMP[..], &["u.cpp"]].concat());
                check(&dump, &[form], &format!("{tag} {i}, level {level}"));
            }
        }
    }
}

/// Each program that a class takes part in, without the friend and with it.
#[test]
fn a_class_in_the_call_counts() {
    for (i, &(text, key)) in WITH_A_CLASS.iter().enumerate() {
        let dir = scratch(&format!("left-class-{i}"));
        fs::write(dir.join("u.cpp"), format!("{COMMON}{text}\n")).unwrap();
        for level in [19, 22] {
            for friend in ["-UB", "-DB"] {
                let dump = kiln(&dir, level, &[&DUMP[..], &[friend, "u.cpp"]].concat());
                let is = said(&dump, key);
                assert!(!is.cert && is.unaccounted != "0", "{level} {friend} {text}: {is:?}");
            }
        }
    }
}

/// Calls whose certificate rests on a class that stands before the function:
/// it is known in the text of one translation unit only.
const NEEDS_THE_ORDER: [&str; 4] = ["n::p0(", "n::p1(", "n::p2(", "n::qk("];

/// The concepts in a precompiled header and in a module file, checked there
/// or in the unit.
#[test]
fn carried_through_a_header_and_a_module() {
    let forms = [NO_SUCH_MEMBER, NO_CANDIDATE_FITS].concat();
    let (concepts, uses) = unit(&forms);
    // Class and function come from the module. The unit that imports it gives
    // no certificate, also where the module checked the concept itself.
    let mut imported = forms.clone();
    for form in &mut imported {
        if form.2.0 && NEEDS_THE_ORDER.iter().any(|f| form.0.contains(f)) {
            form.2 = COUNTS;
        }
    }
    let lost = imported.iter().zip(&forms).filter(|(a, b)| a.2 != b.2).count();
    assert_eq!(lost, 5);
    for level in [19, 22] {
        for (tag, inner, outer) in [("there", &uses[..], ""), ("here", "", &uses[..])] {
            let dir = scratch(&format!("left-carried-{tag}-{level}"));
            let file = |name: &str, text: String| fs::write(dir.join(name), text).unwrap();
            let tag = format!("{tag}, level {level}");
            file("h.h", format!("{concepts}{inner}"));
            file("u.cpp", format!("{outer}int z;\n"));
            let dump = |args: &[&str]| kiln(&dir, level, &[&DUMP[..], args].concat());
            let text = dump(&["-include", "h.h", "u.cpp"]);
            check(&text, &forms, &tag);
            let _ = kiln(&dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
            check(&dump(&["-include-pch", "h.pch", "u.cpp"]), &forms, &format!("{tag}, header"));
            file("m.cppm", format!("export module m;\nexport {{\n{concepts}{inner}}}\n"));
            file("t.cpp", format!("import m;\n{outer}int z;\n"));
            let image = "-fkiln-bmi-image";
            let _ = kiln(&dir, level, &[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
            let module = dump(&[image, "-fmodule-file=m=m.pcm", "t.cpp"]);
            check(&module, &imported, &format!("{tag}, module"));
        }
    }
}

/// A class that is returned certifies only where it is known to stand before
/// the function: in the text of the unit, with its included files and its
/// precompiled header. From a module or a header unit the call counts, also
/// where the class did come first (a true certificate that is lost).
#[test]
fn the_returned_class_and_the_function_in_different_files() {
    const CLASS: &str = "extern \"C++\" struct R { char *p; int e; };\n";
    const FORWARD: &str = "extern \"C++\" struct R;\n";
    const FUNCTION: &str = "extern \"C++\" { namespace n { R f(double *); int f(char *); } }\n";
    const USE: &str = "template <class T> concept C = requires(T t) { n::f(t); };
static_assert(!C<int *>);\n";
    // The file, the unit, and the certificate as text and from a module.
    let cases = [
        ("class, function", CLASS.to_owned(), FUNCTION.to_owned(), true, false),
        ("function, class", format!("{FORWARD}{FUNCTION}"), CLASS.to_owned(), false, false),
        ("both, none", format!("{CLASS}{FUNCTION}"), String::new(), true, false),
        ("none, both", "extern int other;\n".to_owned(), format!("{CLASS}{FUNCTION}"), true, true),
    ];
    for (i, (tag, file, unit, in_text, imported)) in cases.iter().enumerate() {
        for level in [19, 22] {
            let dir = scratch(&format!("left-order-{i}-{level}"));
            let put = |name: &str, text: String| fs::write(dir.join(name), text).unwrap();
            let cert = |args: &[&str], how: &str, expected: bool| {
                let is = said(&kiln(&dir, level, &[&DUMP[..], args].concat()), "C");
                let words: &[&str] = if expected { &[] } else { &["unknown"] };
                assert_eq!(is.cert, expected, "{tag}, {how}, {level}: {is:?}");
                assert_eq!(is.words, words, "{tag}, {how}, {level}");
            };
            put("h.h", file.clone());
            put("rest.h", unit.clone());
            put("u.cpp", format!("#include \"rest.h\"\n{USE}"));
            cert(&["-include", "h.h", "u.cpp"], "text", *in_text);
            let _ = kiln(&dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
            cert(&["-include-pch", "h.pch", "u.cpp"], "precompiled header", *in_text);

            put("m.cppm", format!("export module m;\nexport {{\n{file}}}\n"));
            put("i.cpp", format!("import m;\n{unit}{USE}"));
            for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
                let _ = kiln(&dir, level, &[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
                cert(&[image, "-fmodule-file=m=m.pcm", "i.cpp"], image, *imported);
            }

            let _ = kiln(&dir, level, &["-fmodule-header=user", "h.h", "-o", "hu.pcm"]);
            put("hu.cpp", format!("import \"h.h\";\n{unit}{USE}"));
            cert(&["-fmodule-file=hu.pcm", "hu.cpp"], "header unit", *imported);
        }
    }
}

/// The two programs that lost a true certificate (WP-6247), as a client
/// writes them: a pointer type without its own `<=>`, and the overloads of a
/// conversion.
#[test]
fn as_a_standard_library_writes_them() {
    const PLAIN: &str = "\
namespace std { struct strong_ordering {
  int v;
  static const strong_ordering less, equal, greater;
};
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::greater{1}; }
template <class T> concept Plain =
    requires(T &&t) { static_cast<T &&>(t) <=> static_cast<T &&>(t); } &&
    !requires(T &&t) { operator<=>(static_cast<T &&>(t), static_cast<T &&>(t)); } &&
    !requires(T &&t) { static_cast<T &&>(t).operator<=>(static_cast<T &&>(t)); };
static_assert(Plain<int *>);
";
    const FLOAT: &str = "\
namespace fmt {
enum class form { fixed };
struct to_chars_result { char *ptr; form ec;
  friend bool operator==(const to_chars_result &, const to_chars_result &) = default;
  constexpr explicit operator bool() const noexcept { return ec == form{}; } };
to_chars_result to_chars(char *, char *, float);
to_chars_result to_chars(char *, char *, double, form, int);
to_chars_result to_chars(char *, char *, long double, form, int) noexcept __asm(\"f\");
to_chars_result to_chars(char *, char *, int, int = 10);
to_chars_result to_chars(char *, char *, bool, int = 10) = delete;
template <class T> concept Float =
    requires(T t, char *p) { fmt::to_chars(p, p, t, fmt::form::fixed, 6); };
}
static_assert(!fmt::Float<char *>);
";
    for level in [19, 22] {
        let dir = scratch(&format!("left-library-{level}"));
        for (name, text, words) in [("Plain", PLAIN, LISTED.1), ("fmt::Float", FLOAT, NONE.1)] {
            fs::write(dir.join("u.cpp"), text).unwrap();
            let dump = kiln(&dir, level, &[&DUMP[..], &["u.cpp"]].concat());
            let is = said(&dump, name);
            assert_eq!(
                (is.cert, &is.words.iter().map(String::as_str).collect::<Vec<_>>()[..]),
                (true, words),
                "{name}, {level}: {is:?}"
            );
        }
    }
}

/// The keys of the real headers that this rule certifies, by name: twelve of
/// `__formattable_float`, whose call finds `std::to_chars`, and one of
/// `__3way_builtin_ptr_cmp`. It needs the headers of g++ 13, 14 and 16.1; one
/// that is missing is left out and named.
#[cfg(target_os = "linux")]
#[test]
fn in_the_headers_of_libstdcxx() {
    const TYPES: [&str; 12] = [
        "__int128",
        "bool",
        "char",
        "const char *",
        "const void *",
        "const wchar_t *",
        "int",
        "long long",
        "unsigned __int128",
        "unsigned int",
        "unsigned long long",
        "wchar_t",
    ];
    let own_name = "in_the_headers_of_libstdcxx";
    let dir = scratch("left-libstdcxx");
    let mut text = "#include <format>\n#include <compare>\n".to_owned();
    for t in TYPES {
        writeln!(text, "static_assert(!std::__format::__formattable_float<{t}>);").unwrap();
    }
    text += "static_assert(std::__detail::__3way_builtin_ptr_cmp<void *, void *>);\n";
    fs::write(dir.join("u.cpp"), text).unwrap();
    let sixteen = toolchain::configured_gcc().0;
    // One level and standard each: a run over `<format>` is slow without
    // optimization.
    std::thread::scope(|threads| {
        for (gcc, version, level, std) in [
            ("g++-13", "13", "22", "23"),
            ("g++-14", "14", "19", "20"),
            (&*sixteen, "16", "22", "20"),
        ] {
            let (dir, name) = (&dir, format!("g++ {version}, level {level}, C++{std}"));
            let ask = |what: &str| {
                let out = Command::new(gcc).arg(what).output().ok()?;
                let text = String::from_utf8(out.stdout).unwrap().trim().to_owned();
                out.status.success().then_some(text)
            };
            let is = ask("-dumpversion").unwrap_or_default();
            if is.split('.').next() != Some(version) {
                toolchain::skipped(own_name, &format!("no g++ {version} ({gcc}: {is:?})"));
                continue;
            }
            let libgcc = ask("-print-libgcc-file-name").unwrap();
            let install = Path::new(&libgcc).parent().unwrap().display().to_string();
            threads.spawn(move || {
                let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
                    .args(["--driver-mode=g++", "-stdlib=libstdc++", "-fkiln-written-ref-keys"])
                    .arg(format!("--gcc-install-dir={install}"))
                    .args([format!("-std=gnu++{std}"), format!("-fclang-compat={level}")])
                    .args(DUMP)
                    .args(["-w", "u.cpp"])
                    .current_dir(dir)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
                let dump = String::from_utf8(out.stdout).unwrap();
                for t in TYPES {
                    let float = "std::__format::__formattable_float";
                    assert!(is_certified(&dump, float, t), "{name}: {t}");
                }
                // In 16.1 the pointer comparison has no certificate for a
                // reason that is not a left-out argument.
                let pointers = "std::__detail::__3way_builtin_ptr_cmp";
                let is = is_certified(&dump, pointers, "void *, void *");
                assert_eq!(is, version != "16", "{name}");
            });
        }
    });
}

/// Whether the key of `concept` for the arguments `args` has a certificate.
fn is_certified(dump: &str, concept: &str, args: &str) -> bool {
    let (of, end) = (format!("keys  key=sat:{concept}@"), format!("{args}>"));
    let key = dump.lines().filter(|l| l.starts_with(&of)).find(|l| {
        l.split_once(" rows=")
            .and_then(|(key, _)| key.split_once('<'))
            .is_some_and(|(_, a)| a == end)
    });
    key.unwrap_or_else(|| panic!("no key {concept}<{end}")).ends_with(" cert=1")
}

/// Behind the failure stands a name that depends on a parameter of the
/// enclosing class by its declaration only, or a class of the template
/// itself. g++ completes `X<int>` for each one that has no certificate.
#[test]
fn a_name_the_enclosing_class_declares_is_a_parameter() {
    let forms = [
        ("using In = X<S>;", "t.foo(sizeof(In))", false),
        ("typedef X<S> In;", "t.foo(sizeof(In))", false),
        ("struct In { X<S> x; };", "t.foo(sizeof(In))", false),
        ("template <class V> using In = X<S>;", "t.foo(sizeof(In<int>))", false),
        ("template <class V> struct In { X<S> x; };", "t.foo(sizeof(In<int>))", false),
        ("X<S> x;", "t.foo(sizeof(H))", false),
        ("using In = int;", "t.foo(sizeof(In))", true),
        ("using In = X<S>;", "t.foo()", true),
        ("using In = X<S>;", "t.foo(1)", true),
    ];
    // The class template itself, and a partial specialization of it.
    let heads = [
        ("template <class S> struct H", "H<int>"),
        ("template <class S> struct H; template <class S> struct H<S *>", "H<int *>"),
    ];
    for (i, (member, call, cert)) in forms.into_iter().enumerate() {
        for (head, class) in heads {
            let dir = scratch(&format!("left-enclosing-{i}-{}", class.len()));
            let text = format!(
                "template <class T> struct X {{ T *p; }};
{head} {{ {member}
  template <class T> requires (requires(T t) {{ {call}; }}) static int ff(T);
  template <class T> static int ff(T, ...); }};
constexpr int z = sizeof({class}::ff(static_cast<int *>(nullptr)));
"
            );
            fs::write(dir.join("u.cpp"), text).unwrap();
            for level in [19, 22] {
                let dump = kiln(&dir, level, &[&DUMP[..], &["u.cpp"]].concat());
                let is = said(&dump, &format!("{class}::ff"));
                assert_eq!(is.cert, cert, "{level} {class} {member} {call}: {is:?}");
            }
        }
    }
}
