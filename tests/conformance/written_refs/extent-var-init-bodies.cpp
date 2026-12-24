// The initializer of a variable of dependent type is evaluated at each
// instantiation, so the declaration extent of its template holds none of
// the bodies it runs. The variable walks them itself (WP-5824, spec/ast.md
// §18.14.11), as the extent does for a variable of type `int`: a
// substitution in the body of a plain constexpr function, however many
// calls away, charges the variable and so every reader. Every row of
// section 1 is `unaccounted=1`, whatever the declared type, the kind of
// variable, or the form of the read in the body; its `int` twins agree.
// Section 2 stays complete; section 3 is charged conservatively, as the
// `int` twin is. Section 4: a concept-id with nothing to charge commits no
// key, and its reader stays complete; one with something to charge is
// either a key's own miss (`NW<long>`) or the reader's (`NC<W<long>>`).
// Section 5: a function named without a call, and a default argument.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-bodies.refs

struct X { X(); };
struct Late;
struct A8 { char c[8]; };
struct A1 { char c[1]; };
template <class U> struct W { W() noexcept(sizeof(U) == 8 && noexcept(X())); };
template <class T, T V> struct IC { static constexpr T value = V; };
template <bool B, class A, class C> struct Pick { using type = A; };
template <class A, class C> struct Pick<false, A, C> { using type = C; };

// 1a. The kind of variable, over one function.
constexpr int f() { return noexcept(W<long>()) ? 1 : 2; }
constexpr int g() { return f(); }
template <class T> constexpr T v1 = f();
template <class T> using R1 = IC<int, v1<T>>;
using r1 = R1<int>;
template <class T> constexpr int v2 = f();
template <class T> using R2 = IC<int, v2<T>>;
using r2 = R2<int>;
template <class T> constexpr const T &v3 = f();
template <class T> using R3 = IC<int, (int)v3<T>>;
using r3 = R3<int>;
template <class T> struct M4 { static constexpr T v = f(); };
template <class T> using R4 = IC<int, M4<T>::v>;
using r4 = R4<int>;
template <class T> struct M5 { static const T v; };
template <class T> const T M5<T>::v = f();
template <class T> using R5 = IC<int, M5<T>::v>;
using r5 = R5<int>;
template <class T> constexpr T v6 = 0;
template <class T> constexpr T v6<T *> = f();
template <class T> using R6 = IC<int, v6<T *>>;
using r6 = R6<int>;
template <class T> struct B7 { T i; };
template <class T> constexpr B7<T> v7 = {f()};
template <class T> using R7 = IC<int, v7<T>.i>;
using r7 = R7<int>;
template <class T> constexpr T v8 = g();
template <class T> concept C8 = v8<T> == 1;
constexpr bool r8 = C8<int>;
struct M9 { template <class U> static constexpr U v = f(); };
template <class T> using R9 = IC<int, M9::v<T>>;
using r9 = R9<int>;

// 1b. The form of the read in the body, over a variable of type `T`.
constexpr int fa() { return __is_complete_type(Late) ? 1 : 2; }
template <class T> constexpr T a1 = fa();
template <class T> using Q1 = IC<int, a1<T>>;
using q1 = Q1<int>;
struct Yc { int i; template <class U> constexpr Yc(U *) : i(noexcept(U()) ? 1 : 2) {} };
constexpr int fb() { return Yc((X *)nullptr).i; }
template <class T> constexpr T a2 = fb();
template <class T> using Q2 = IC<int, a2<T>>;
using q2 = Q2<int>;
template <class U> struct Yg { int i; constexpr Yg(U) : i(noexcept(X()) ? 1 : 2) {} };
constexpr int fc() { return Yg(0).i; }
template <class T> constexpr T a3 = fc();
template <class T> using Q3 = IC<int, a3<T>>;
using q3 = Q3<int>;
template <class U> struct Yd { int *p; constexpr ~Yd() { *p = noexcept(U()) ? 1 : 2; } };
constexpr int fd() { int r = 0; { Yd<X> y{&r}; } return r; }
template <class T> constexpr T a4 = fd();
template <class T> using Q4 = IC<int, a4<T>>;
using q4 = Q4<int>;
template <class U> constexpr int w5 = noexcept(U()) ? 1 : 2;
constexpr int fe() { return w5<X>; }
template <class T> constexpr T a5 = fe();
template <class T> using Q5 = IC<int, a5<T>>;
using q5 = Q5<int>;
template <class U> constexpr int h6(U *, int i = noexcept(U()) ? 1 : 2) { return i; }
constexpr int ff() { return h6((X *)nullptr); }
template <class T> constexpr T a6 = ff();
template <class T> using Q6 = IC<int, a6<T>>;
using q6 = Q6<int>;

// 1c. Keys of the body's own reads that are not certified: a base clause, a
//     partial specialization and an alias.
template <class U> struct P7 : IC<int, noexcept(U()) ? 1 : 2> {};
constexpr int fg() { return P7<X>::value; }
template <class T> constexpr T a7 = fg();
template <class T> using Q7 = IC<int, a7<T>>;
using q7 = Q7<int>;
template <class U, class = void> struct P8 { static constexpr int n = 2; };
template <class U>
struct P8<U, typename Pick<noexcept(U()), void, int>::type> { static constexpr int n = 1; };
constexpr int fh() { return P8<X>::n; }
template <class T> constexpr T a8 = fh();
template <class T> using Q8 = IC<int, a8<T>>;
using q8 = Q8<int>;
template <class U> using L9 = IC<int, noexcept(U()) ? 1 : 2>;
constexpr int fi() { return L9<X>::value; }
template <class T> constexpr T a9 = fi();
template <class T> using Q9 = IC<int, a9<T>>;
using q9 = Q9<int>;

// 1d. The same reads in a constructor's run.
struct Y1 { int i; constexpr Y1() : i(__is_complete_type(Late) ? 1 : 2) {} };
template <class T> constexpr T b1 = Y1().i;
template <class T> using S1 = IC<int, b1<T>>;
using s1 = S1<int>;
struct Y2 { int i; constexpr Y2() : i(w5<X>) {} };
template <class T> constexpr T b2 = Y2().i;
template <class T> using S2 = IC<int, b2<T>>;
using s2 = S2<int>;

// 2. Complete.
constexpr int c() { return 3; }
constexpr int c2(int n) { int s = 0; for (int i = 0; i < n; ++i) s += c(); return s; }
template <class T> constexpr T d1 = c2(2);
template <class T> using D1 = IC<int, d1<T>>;
using dd1 = D1<int>;
constexpr int cs() { return sizeof(int) + __is_same(int, long); }
template <class T> constexpr T d2 = cs();
template <class T> using D2 = IC<int, d2<T>>;
using dd2 = D2<int>;
template <class T> constexpr T d3 = c2(c());
template <class T> using D3 = IC<int, d3<T>>;
using dd3 = D3<int>;

// 3. Conservative: `X`'s row covers `noexcept(X())`.
constexpr int k() { return noexcept(X()) ? 1 : 2; }
template <class T> constexpr T e1 = k();
template <class T> using E1 = IC<int, e1<T>>;
using ee1 = E1<int>;
template <class T> constexpr int e2 = k();
template <class T> using E2 = IC<int, e2<T>>;
using ee2 = E2<int>;

// 4. A concept with nothing to charge (`NC<X>`) and its twin (`NW<long>`).
template <class U> concept NC = noexcept(U());
template <class U> concept NW = noexcept(W<U>());
template <class T> constexpr T n1 = NC<X> ? 1 : 2;
template <class T> using N1 = IC<int, n1<T>>;
using nn1 = N1<int>;
template <class T> constexpr T n2 = NW<long> ? 1 : 2;
template <class T> using N2 = IC<int, n2<T>>;
using nn2 = N2<int>;
template <class T> constexpr T n3 = NC<W<long>> ? 1 : 2;
template <class T> using N3 = IC<int, n3<T>>;
using nn3 = N3<int>;

// 5. A function the initializer names without calling it, and a default
// argument it uses. Two versions each: the second adds an explicit
// specialization that no row or key of the reader names, and the value
// changes, so the readers of both are charged.
template <int N> struct I { static constexpr int n = N; };
namespace fna {
template <class V> struct Z { Z() noexcept(sizeof(V) == 8 && noexcept(X())); };
constexpr int fx() { return noexcept(Z<long>()) ? 1 : 2; }
constexpr int call(int (*f)()) { return f(); }
constexpr int callr(int (&f)()) { return f(); }
template <class T> constexpr T v = call(fx);
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr T w = callr(fx);
template <class T> using Q = I<w<T>>;
using q = Q<int>;
static_assert(r::n == 2 && q::n == 2);
}
namespace fnb {
template <class V> struct Z { Z() noexcept(sizeof(V) == 8 && noexcept(X())); };
template <> struct Z<long> { Z() noexcept; };
constexpr int fx() { return noexcept(Z<long>()) ? 1 : 2; }
constexpr int call(int (*f)()) { return f(); }
constexpr int callr(int (&f)()) { return f(); }
template <class T> constexpr T v = call(fx);
template <class T> using R = I<v<T>>;
using r = R<int>;
template <class T> constexpr T w = callr(fx);
template <class T> using Q = I<w<T>>;
using q = Q<int>;
static_assert(r::n == 1 && q::n == 1);
}
namespace dfa {
template <class A> struct Yt { char c[2]; Yt(...); };
template <class A> Yt(A) -> Yt<A>;
constexpr int f(int i = (int)sizeof(Yt('a'))) { return i; }
template <class T> constexpr T v = f();
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2);
}
namespace dfb {
template <class A> struct Yt { char c[2]; Yt(...); };
template <class A> Yt(A) -> Yt<A>;
template <> struct Yt<char> { char c; Yt(char); };
constexpr int f(int i = (int)sizeof(Yt('a'))) { return i; }
template <class T> constexpr T v = f();
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 1);
}

// 6. The conversion to a function pointer leads to the call operator's body.
// Two versions; `lamclean` stays complete.
namespace lamlocal1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { int (*p)() = [] { return rd() ? 1 : 2; }; return p(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamlocal2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { int (*p)() = [] { return rd() ? 1 : 2; }; return p(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamplus1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { return (+[] { return rd() ? 1 : 2; })(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamplus2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { return (+[] { return rd() ? 1 : 2; })(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamarg1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int ap(int (*p)()) { return p(); }
constexpr int g() { return ap([] { return rd() ? 1 : 2; }); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamarg2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int ap(int (*p)()) { return p(); }
constexpr int g() { return ap([] { return rd() ? 1 : 2; }); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamgeneric1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { int (*p)(int) = [](auto) { return rd() ? 1 : 2; }; return p(1); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamgeneric2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { int (*p)(int) = [](auto) { return rd() ? 1 : 2; }; return p(1); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamgenericret1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { int (*p)(int) = [](auto) -> int { return rd() ? 1 : 2; }; return p(1); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamgenericret2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { int (*p)(int) = [](auto) -> int { return rd() ? 1 : 2; }; return p(1); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamvar1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int (*q)() = [] { return rd() ? 1 : 2; };
constexpr int g() { return q(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamvar2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int (*q)() = [] { return rd() ? 1 : 2; };
constexpr int g() { return q(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamctor1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Y { int i; constexpr Y() : i((+[] { return rd() ? 1 : 2; })()) {} };
constexpr int g() { return Y().i; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamctor2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Y { int i; constexpr Y() : i((+[] { return rd() ? 1 : 2; })()) {} };
constexpr int g() { return Y().i; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamdirect1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
template <class T> constexpr T t = (+[] { return rd() ? 1 : 2; })();
template <class T> constexpr int i = (+[] { return rd() ? 1 : 2; })();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 2 && ri::n == 2);
}
namespace lamdirect2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
template <class T> constexpr T t = (+[] { return rd() ? 1 : 2; })();
template <class T> constexpr int i = (+[] { return rd() ? 1 : 2; })();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
namespace lamclean {
constexpr int g() { int (*p)() = [] { return 1; }; return p(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
using rt = RT<int>;
using ri = RI<int>;
static_assert(rt::n == 1 && ri::n == 1);
}
