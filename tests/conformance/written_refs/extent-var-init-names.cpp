// A variable of dependent type names a variable that something else may have
// initialized already (WP-5824, spec/ast.md §18.14.11). What the named
// variable's initialization substituted is in its own key, not in the
// reader's extent, so the initializer's walk hands each variable and
// enumerator it names to the body rules, as it does each function. The
// certificate of a reader does not depend on which use came first.
//
// One namespace a row: `aNN` has no earlier use, `bNN` has one (`earlier`).
// `R` reads the variable of type `T`, `Q` its twin of type `int`. The value
// follows an exception specification: that of `Cl<long>`'s constructor, which
// no row names, or that of the plain class `X`.
// Section 1: 01 to 09 vary the initializer of the named variable, 11 to 27
// the way to name it. Section 2: a concept-id and a lambda over a plain class.
// Section 3: the kinds of variable, and a concept as the reader.
// Section 4: controls, charged before WP-5824 too.
// Every `R`, `Q` and `C` of sections 1 to 4 is `cert=0`, with its own count.
// Section 5: with nothing to charge the reader stays complete, after an
// earlier use or not.
// Section 6 is a known gap (WP-5834): a class-property trait, and what an
// explicit specialization's `noexcept` decides. It expects today's `cert=1`.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-names.refs

struct X { X(); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
template <int N> struct I { static constexpr int n = N; };

// 1. The forms.
// `noexcept(U())`
namespace a01 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b01 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// concept-id over a class template `NC<Wrap<U>>`
namespace a03 {
using W = Cl<long>;
template <class U> concept NC = noexcept(U());
template <class U> struct Wrap { U u; };
template <class U> constexpr int wv = NC<Wrap<U>> ? 1 : 2;
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b03 {
using W = Cl<long>;
template <class U> concept NC = noexcept(U());
template <class U> struct Wrap { U u; };
template <class U> constexpr int wv = NC<Wrap<U>> ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// call of a constexpr function template with an argument
namespace a04 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
template <class U> constexpr int wv = f((U *)nullptr);
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b04 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
template <class U> constexpr int wv = f((U *)nullptr);
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// call `f<U>()`, the body evaluates a concept
namespace a05 {
using W = Cl<long>;
template <class U> concept NC = noexcept(U());
template <class U> constexpr int f() { return NC<U> ? 1 : 2; }
template <class U> constexpr int wv = f<U>();
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b05 {
using W = Cl<long>;
template <class U> concept NC = noexcept(U());
template <class U> constexpr int f() { return NC<U> ? 1 : 2; }
template <class U> constexpr int wv = f<U>();
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// `sizeof` of an alias template specialization
namespace a06 {
using W = Cl<long>;
template <bool B> struct Pick { char c[1]; };
template <> struct Pick<false> { char c[2]; };
template <class U> using Al = Pick<noexcept(U())>;
template <class U> constexpr int wv = (int)sizeof(Al<U>);
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b06 {
using W = Cl<long>;
template <bool B> struct Pick { char c[1]; };
template <> struct Pick<false> { char c[2]; };
template <class U> using Al = Pick<noexcept(U())>;
template <class U> constexpr int wv = (int)sizeof(Al<U>);
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// member of a partial specialization chosen by a default template argument
namespace a07 {
using W = Cl<long>;
template <class U, bool = noexcept(U())> struct Da { static constexpr int k = 1; };
template <class U> struct Da<U, false> { static constexpr int k = 2; };
template <class U> constexpr int wv = Da<U>::k;
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b07 {
using W = Cl<long>;
template <class U, bool = noexcept(U())> struct Da { static constexpr int k = 1; };
template <class U> struct Da<U, false> { static constexpr int k = 2; };
template <class U> constexpr int wv = Da<U>::k;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// `requires` expression
namespace a08 {
using W = Cl<long>;
template <class U> constexpr int wv = requires { requires noexcept(U()); } ? 1 : 2;
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b08 {
using W = Cl<long>;
template <class U> constexpr int wv = requires { requires noexcept(U()); } ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// `sizeof` of a class template specialization
namespace a09 {
using W = Cl<long>;
template <bool B> struct Pick { char c[1]; };
template <> struct Pick<false> { char c[2]; };
template <class U> constexpr int wv = (int)sizeof(Pick<noexcept(U())>);
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b09 {
using W = Cl<long>;
template <bool B> struct Pick { char c[1]; };
template <> struct Pick<false> { char c[2]; };
template <class U> constexpr int wv = (int)sizeof(Pick<noexcept(U())>);
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// static member of a nested class `S<W>::In::k`
namespace a11 {
using W = Cl<long>;
template <class U> struct S { struct In { static constexpr int k = noexcept(U()) ? 1 : 2; }; };
template <class T> constexpr T v = S<W>::In::k;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b11 {
using W = Cl<long>;
template <class U> struct S { struct In { static constexpr int k = noexcept(U()) ? 1 : 2; }; };
constexpr int earlier() { return S<W>::In::k; }
template <class T> constexpr T v = S<W>::In::k;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = S<W>::In::k;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// static data member of a class template `S<W>::k`
namespace a12 {
using W = Cl<long>;
template <class U> struct S { static constexpr int k = noexcept(U()) ? 1 : 2; };
template <class T> constexpr T v = S<W>::k;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b12 {
using W = Cl<long>;
template <class U> struct S { static constexpr int k = noexcept(U()) ? 1 : 2; };
constexpr int earlier() { return S<W>::k; }
template <class T> constexpr T v = S<W>::k;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = S<W>::k;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// the same through a base class `D::k`
namespace a13 {
using W = Cl<long>;
template <class U> struct S { static constexpr int k = noexcept(U()) ? 1 : 2; };
struct D : S<W> {};
template <class T> constexpr T v = D::k;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b13 {
using W = Cl<long>;
template <class U> struct S { static constexpr int k = noexcept(U()) ? 1 : 2; };
struct D : S<W> {};
constexpr int earlier() { return D::k; }
template <class T> constexpr T v = D::k;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = D::k;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// static data member template `S<W>::t<W>`
namespace a14 {
using W = Cl<long>;
template <class U> struct S { template <class V> static constexpr int t = noexcept(V()) ? 1 : 2; };
template <class T> constexpr T v = S<W>::t<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b14 {
using W = Cl<long>;
template <class U> struct S { template <class V> static constexpr int t = noexcept(V()) ? 1 : 2; };
constexpr int earlier() { return S<W>::t<W>; }
template <class T> constexpr T v = S<W>::t<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = S<W>::t<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// reference variable template `w<W>`
namespace a15 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class U> constexpr const int &w = wv<U>;
template <class T> constexpr T v = w<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b15 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class U> constexpr const int &w = wv<U>;
constexpr int earlier() { return w<W>; }
template <class T> constexpr T v = w<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = w<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// function argument `id(wv<W>)`
namespace a16 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int id(int i) { return i; }
template <class T> constexpr T v = id(wv<W>);
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b16 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int id(int i) { return i; }
constexpr int earlier() { return id(wv<W>); }
template <class T> constexpr T v = id(wv<W>);
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = id(wv<W>);
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// conditional `true ? wv<W> : 0`
namespace a17 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = true ? wv<W> : 0;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b17 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return true ? wv<W> : 0; }
template <class T> constexpr T v = true ? wv<W> : 0;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = true ? wv<W> : 0;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// sum `0 + wv<W>`
namespace a18 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = 0 + wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b18 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return 0 + wv<W>; }
template <class T> constexpr T v = 0 + wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = 0 + wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// member of a variable template specialization `w<W>.a`, its calls a constexpr function template
namespace a19 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
struct P { int a; };
template <class U> constexpr P w = {f((U *)nullptr)};
template <class T> constexpr T v = w<W>.a;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b19 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
struct P { int a; };
template <class U> constexpr P w = {f((U *)nullptr)};
constexpr int earlier() { return w<W>.a; }
template <class T> constexpr T v = w<W>.a;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = w<W>.a;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// element of a variable template specialization `w<W>[0]`, its calls a constexpr function template
namespace a20 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
template <class U> constexpr int w[1] = {f((U *)nullptr)};
template <class T> constexpr T v = w<W>[0];
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b20 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
template <class U> constexpr int w[1] = {f((U *)nullptr)};
constexpr int earlier() { return w<W>[0]; }
template <class T> constexpr T v = w<W>[0];
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = w<W>[0];
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// member of a static data member of class type `S<W>::p.a`, its calls a constexpr function template
namespace a21 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
struct P { int a; };
template <class U> struct S { static constexpr P p{f((U *)nullptr)}; };
template <class T> constexpr T v = S<W>::p.a;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b21 {
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
struct P { int a; };
template <class U> struct S { static constexpr P p{f((U *)nullptr)}; };
constexpr int earlier() { return S<W>::p.a; }
template <class T> constexpr T v = S<W>::p.a;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = S<W>::p.a;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// enumerator of a class template `E<W>::e`,
// after another variable template evaluated the concept-id it names
namespace a22 {
using W = Cl<long>;
template <class U> concept NC = noexcept(U());
template <class U> struct Wrap { U u; };
template <class U> constexpr int other = NC<Wrap<U>> ? 1 : 2;
template <class U> struct E { enum { e = NC<Wrap<U>> ? 1 : 2 }; };
template <class T> constexpr T v = (int)E<W>::e;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b22 {
using W = Cl<long>;
template <class U> concept NC = noexcept(U());
template <class U> struct Wrap { U u; };
template <class U> constexpr int other = NC<Wrap<U>> ? 1 : 2;
template <class U> struct E { enum { e = NC<Wrap<U>> ? 1 : 2 }; };
constexpr int earlier() { return other<W>; }
template <class T> constexpr T v = (int)E<W>::e;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = (int)E<W>::e;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// a constructor argument
namespace a24 {
using W = Cl<long>;
struct Z { int i; constexpr Z(int j) : i(j) {} };
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = Z(wv<W>).i;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b24 {
using W = Cl<long>;
struct Z { int i; constexpr Z(int j) : i(j) {} };
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = Z(wv<W>).i;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = Z(wv<W>).i;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// through its address
namespace a25 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = *&wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b25 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return *&wv<W>; }
template <class T> constexpr T v = *&wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = *&wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// compared
namespace a26 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = wv<W> == 2 ? 2 : 1;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b26 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W> == 2 ? 2 : 1;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W> == 2 ? 2 : 1;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// a named cast
namespace a27 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = static_cast<int>(wv<W>);
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b27 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = static_cast<int>(wv<W>);
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = static_cast<int>(wv<W>);
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// 2. Over a plain class.
// concept-id `NC<U>`
namespace a31 {
using W = X;
template <class U> concept NC = noexcept(U());
template <class U> constexpr int wv = NC<U> ? 1 : 2;
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b31 {
using W = X;
template <class U> concept NC = noexcept(U());
template <class U> constexpr int wv = NC<U> ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// call of a lambda
namespace a32 {
using W = X;
template <class U> constexpr int wv = [] { return noexcept(U()) ? 1 : 2; }();
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b32 {
using W = X;
template <class U> constexpr int wv = [] { return noexcept(U()) ? 1 : 2; }();
constexpr int earlier() { return wv<W>; }
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = wv<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// 3. The kinds of variable; a concept as the reader.
namespace b23 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<W>; }
template <class T> struct M { static constexpr T v = wv<W>; };
template <class T> constexpr const T &c = wv<W>;
template <class T> constexpr int p = 0;
template <class T> constexpr T p<T *> = wv<W>;
template <class T> constexpr T v = wv<W>;
template <class T> using R1 = I<M<T>::v>;
template <class T> using R2 = I<c<T>>;
template <class T> using R3 = I<p<T>>;
template <class T> concept C = v<T> == 2;
using r1 = R1<int>;
using r2 = R2<int>;
using r3 = R3<int *>;
static_assert(r1::n == 2 && r2::n == 2 && r3::n == 2 && C<int>);
}

// 4. Controls.
// variable template declared `auto`
namespace a41 {
using W = Cl<long>;
template <class U> constexpr auto w = noexcept(U()) ? 1 : 2;
template <class T> constexpr T v = w<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b41 {
using W = Cl<long>;
template <class U> constexpr auto w = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return w<W>; }
template <class T> constexpr T v = w<W>;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = w<W>;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// structured binding of a variable template specialization
namespace a42 {
using W = Cl<long>;
struct P { int a, b; };
template <class U> constexpr P w = {noexcept(U()) ? 1 : 2, 0};
const auto &[a, b] = w<W>;
template <class T> constexpr T v = a;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b42 {
using W = Cl<long>;
struct P { int a, b; };
template <class U> constexpr P w = {noexcept(U()) ? 1 : 2, 0};
const auto &[a, b] = w<W>;
constexpr int earlier() { return a; }
template <class T> constexpr T v = a;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = a;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// default member that reads `wv<W>`
namespace a43 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
struct M { int i = wv<W>; };
template <class T> constexpr T v = M{}.i;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b43 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
struct M { int i = wv<W>; };
constexpr int earlier() { return M{}.i; }
template <class T> constexpr T v = M{}.i;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = M{}.i;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// default function argument that reads `wv<W>`
namespace a44 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int d(int i = wv<W>) { return i; }
template <class T> constexpr T v = d();
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b44 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int d(int i = wv<W>) { return i; }
constexpr int earlier() { return d(); }
template <class T> constexpr T v = d();
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = d();
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// plain variable initialized from `wv<W>`
namespace a45 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int p = wv<W>;
template <class T> constexpr T v = p;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b45 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int p = wv<W>;
constexpr int earlier() { return p; }
template <class T> constexpr T v = p;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = p;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// enumerator of a plain enumeration
namespace a46 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
enum En { en = wv<W> };
template <class T> constexpr T v = (int)en;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b46 {
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
enum En { en = wv<W> };
constexpr int earlier() { return (int)en; }
template <class T> constexpr T v = (int)en;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = (int)en;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// no other variable: `noexcept(W())` directly
namespace a47 {
using W = Cl<long>;
template <class T> constexpr T v = noexcept(W()) ? 1 : 2;
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace b47 {
using W = Cl<long>;
constexpr int earlier() { return noexcept(W()) ? 1 : 2; }
template <class T> constexpr T v = noexcept(W()) ? 1 : 2;
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr int i = noexcept(W()) ? 1 : 2;
template <class T> using Q = I<i<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}

// 5. Nothing to charge, named after an earlier use or not.
template <class U> constexpr int w51 = 1;
template <class T> constexpr T v51 = w51<X>;
template <class T> using R51 = I<v51<T>>;
using r51 = R51<int>;
template <class U> constexpr int w52 = 2;
template <> constexpr int w52<X> = 1;
template <class U> constexpr int w53 = 2;
template <class U> constexpr int w53<U *> = 1;
template <class U> struct S54 { static constexpr int k = 1; enum { e = 1 }; };
constexpr int earlier() { return w52<X> + w53<X *> + S54<X>::k + (int)S54<X>::e; }
template <class T> constexpr T v52 = w52<X>;
template <class T> using R52 = I<v52<T>>;
using r52 = R52<int>;
template <class T> constexpr T v53 = w53<X *>;
template <class T> using R53 = I<v53<T>>;
using r53 = R53<int>;
template <class T> constexpr T v54 = S54<X>::k + (int)S54<X>::e;
template <class T> using R54 = I<v54<T>>;
using r54 = R54<int>;
// `sizeof` in the named variable charges, as it does a variable of type
// `int`: only caution, the value cannot change.
template <class U> constexpr int w55 = (int)sizeof(U);
template <class T> constexpr T v55 = w55<X>;
template <class T> using R55 = I<v55<T>>;
using r55 = R55<int>;
template <class T> constexpr int i55 = w55<X>;
template <class T> using Q55 = I<i55<T>>;
using q55 = Q55<int>;

// 6. Known gap: a class-property trait.
template <class U> constexpr int w61 = __is_nothrow_constructible(U) ? 1 : 2;
template <class T> constexpr T v61 = w61<X>;
template <class T> using R61 = I<v61<T>>;
using r61 = R61<int>;
template <class T> constexpr int v62 = w61<X>;
template <class T> using R62 = I<v62<T>>;
using r62 = R62<int>;
static_assert(r51::n == 1 && r52::n == 1 && r53::n == 1 && r54::n == 2 && r55::n == 1);
static_assert(q55::n == 1 && r61::n == 2 && r62::n == 2);

// Known gap (WP-5834), one program in two versions, `s1` and `s2`. They differ
// in the exception specification of the explicit specialization `Cl<long>`,
// which no row or key names. The values differ (2 and 1), and every reader is
// `cert=1` in both: through a concept (`R1`, `Q1`), a compound requirement
// (`R2`, `Q2`), a trait (`R3`, `Q3`), and read directly by a variable of type
// `int` (`Q4`). The direct read by a variable of type `T` is charged (`R4`),
// but not one inside a template argument (`R5`) or an array bound under
// `sizeof` (`R6`), nor a variable of type `int` it names (`R7`).
namespace s1 {
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8); };
template <> struct Cl<long> { Cl(); };
template <class U> concept NC = noexcept(U());
template <class U> concept NR = requires { { U() } noexcept; };
template <class T> constexpr T v1 = NC<Cl<long>> ? 1 : 2;
template <class T> using R1 = I<v1<T>>;
using r1 = R1<int>;
template <class T> constexpr int i1 = NC<Cl<long>> ? 1 : 2;
template <class T> using Q1 = I<i1<T>>;
using q1 = Q1<int>;
template <class T> constexpr T v2 = NR<Cl<long>> ? 1 : 2;
template <class T> using R2 = I<v2<T>>;
using r2 = R2<int>;
template <class T> constexpr int i2 = NR<Cl<long>> ? 1 : 2;
template <class T> using Q2 = I<i2<T>>;
using q2 = Q2<int>;
template <class T> constexpr T v3 = __is_nothrow_constructible(Cl<long>) ? 1 : 2;
template <class T> using R3 = I<v3<T>>;
using r3 = R3<int>;
template <class T> constexpr int i3 = __is_nothrow_constructible(Cl<long>) ? 1 : 2;
template <class T> using Q3 = I<i3<T>>;
using q3 = Q3<int>;
template <class T> constexpr T v4 = noexcept(Cl<long>()) ? 1 : 2;
template <class T> using R4 = I<v4<T>>;
using r4 = R4<int>;
template <class T> constexpr int i4 = noexcept(Cl<long>()) ? 1 : 2;
template <class T> using Q4 = I<i4<T>>;
using q4 = Q4<int>;
template <bool B> struct Pk { static constexpr int n = 2; };
template <> struct Pk<true> { static constexpr int n = 1; };
template <class T> constexpr T v5 = Pk<noexcept(Cl<long>())>::n;
template <class T> using R5 = I<v5<T>>;
using r5 = R5<int>;
template <class T> constexpr T v6 = (int)sizeof(char[noexcept(Cl<long>()) ? 1 : 2]);
template <class T> using R6 = I<v6<T>>;
using r6 = R6<int>;
constexpr int j7 = noexcept(Cl<long>()) ? 1 : 2;
template <class T> constexpr T v7 = j7;
template <class T> using R7 = I<v7<T>>;
using r7 = R7<int>;
static_assert(r1::n == 2 && r2::n == 2 && r3::n == 2 && r4::n == 2);
static_assert(r5::n == 2 && r6::n == 2 && r7::n == 2);
static_assert(q1::n == 2 && q2::n == 2 && q3::n == 2 && q4::n == 2);
}
namespace s2 {
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8); };
template <> struct Cl<long> { Cl() noexcept; };
template <class U> concept NC = noexcept(U());
template <class U> concept NR = requires { { U() } noexcept; };
template <class T> constexpr T v1 = NC<Cl<long>> ? 1 : 2;
template <class T> using R1 = I<v1<T>>;
using r1 = R1<int>;
template <class T> constexpr int i1 = NC<Cl<long>> ? 1 : 2;
template <class T> using Q1 = I<i1<T>>;
using q1 = Q1<int>;
template <class T> constexpr T v2 = NR<Cl<long>> ? 1 : 2;
template <class T> using R2 = I<v2<T>>;
using r2 = R2<int>;
template <class T> constexpr int i2 = NR<Cl<long>> ? 1 : 2;
template <class T> using Q2 = I<i2<T>>;
using q2 = Q2<int>;
template <class T> constexpr T v3 = __is_nothrow_constructible(Cl<long>) ? 1 : 2;
template <class T> using R3 = I<v3<T>>;
using r3 = R3<int>;
template <class T> constexpr int i3 = __is_nothrow_constructible(Cl<long>) ? 1 : 2;
template <class T> using Q3 = I<i3<T>>;
using q3 = Q3<int>;
template <class T> constexpr T v4 = noexcept(Cl<long>()) ? 1 : 2;
template <class T> using R4 = I<v4<T>>;
using r4 = R4<int>;
template <class T> constexpr int i4 = noexcept(Cl<long>()) ? 1 : 2;
template <class T> using Q4 = I<i4<T>>;
using q4 = Q4<int>;
template <bool B> struct Pk { static constexpr int n = 2; };
template <> struct Pk<true> { static constexpr int n = 1; };
template <class T> constexpr T v5 = Pk<noexcept(Cl<long>())>::n;
template <class T> using R5 = I<v5<T>>;
using r5 = R5<int>;
template <class T> constexpr T v6 = (int)sizeof(char[noexcept(Cl<long>()) ? 1 : 2]);
template <class T> using R6 = I<v6<T>>;
using r6 = R6<int>;
constexpr int j7 = noexcept(Cl<long>()) ? 1 : 2;
template <class T> constexpr T v7 = j7;
template <class T> using R7 = I<v7<T>>;
using r7 = R7<int>;
static_assert(r1::n == 1 && r2::n == 1 && r3::n == 1 && r4::n == 1);
static_assert(r5::n == 1 && r6::n == 1 && r7::n == 1);
static_assert(q1::n == 1 && q2::n == 1 && q3::n == 1 && q4::n == 1);
}
