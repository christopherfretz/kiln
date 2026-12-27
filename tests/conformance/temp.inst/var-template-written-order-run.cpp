//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ 13, 14 and 16 order the variables of some of these expressions differently
// WP-5674: the variables that the non-dependent expressions of a template
// name are defined, and so initialized, in the order they are written, as with
// clang 22 and 19: in an operator, a comma, `&&`, `?:`, a call's arguments, a
// braced list, a template argument, and across statements. The order is
// unspecified ([basic.start.dynamic]/1), but programs see it.
extern "C" int printf(const char *, ...);
inline int order[100], count;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } };
template<class T> T v = T();
template<class T> struct M { static T v; };
template<class T> T M<T>::v = T();
#define V(N) v<S<N>>.id
#define W(N) M<S<N>>::v.id
template<auto *P> struct A { static int f() { return P->id; } };
template<auto *P> int fa() { return P->id; }
template<class U, int N> int body() { return V(N); }
int add(int a, int b, int c = 0) { return a + b + c; }
struct B { int a, b, c; };
struct K { int a, b; K(int x, int y) : a(x), b(y) {} };
template<class U> int two() { return V(1) + W(2); }
template<class U> int three() { return V(3) + W(4) + V(5); }
template<class U> int comma() { return (void)V(6), (void)W(7), V(8); }
template<class U> int logical() { return V(9) && W(10) || V(11); }
template<class U> int conditional() { return V(12) ? W(13) : V(14); }
template<class U> int call() { return add(V(15), W(16), V(17)); }
template<class U> int braces() { B b{V(18), W(19), V(20)}; K k{V(21), V(22)}; return b.a + k.a; }
template<class U> int argument() { return V(23) + A<&v<S<24>>>::f() + V(25) + fa<&v<S<26>>>() + V(27); }
template<class U> int function() { return body<int, 28>() + V(29) + body<int, 30>(); }
template<class U> int statements() { int r = A<&v<S<31>>>::f(); r += V(32); if (r) r += A<&M<S<33>>::v>::f(); return r + V(34); }
template<class U> int subscript() { static int a[100]; return a[V(35)] + a[W(36)]; }
template<class U> struct C { int a, b; C() : a(A<&v<S<37>>>::f()), b(V(38)) { a += V(39); } };
int defaults(int a = V(40) + W(41), int b = V(42)) { return a + b; }
template<class U> int defaulted() { return defaults() + V(43); }
// In a discarded statement: none, and the later uses keep their place.
template<class U> int discarded() { if constexpr (sizeof(U) == 1) return A<&v<S<99>>>::f() + V(98); else return A<&v<S<44>>>::f() + V(45); }
// A function between the variable and the one its initializer reads (g++: 0).
template<class U> int through = fa<&v<S<46>>>();
int from_through = through<int>;
int later() { return V(46); }
// The initializer of a static data member: with that member, not its class.
template<class U> int first() { return V(47); }
template<class U> struct R { static int s, unused; static inline int in = V(49) + A<&v<S<50>>>::f(), out = fa<&v<S<97>>>(); };
template<class U> int R<U>::s = first<int>() + fa<&v<S<48>>>();
template<class U> int R<U>::unused = A<&v<S<96>>>::f();
R<int> object;
template<class U> int members() { return R<U>::s + R<U>::in; }
int main() {
  if (from_through != 46 || later() != 46) return 3;
  int r = two<int>() + three<int>() + comma<int>() + logical<int>() + conditional<int>() + call<int>() + braces<int>();
  r += argument<int>() + function<int>() + statements<int>() + subscript<int>() + C<int>().a + defaulted<int>() + discarded<int>() + members<int>();
  for (int i = 0; i < count; ++i)
    if (order[i] != (!i ? 46 : i < 46 ? i : i + 1)) return printf("%d is number %d\n", order[i], i), 1;
  return count == 50 ? 0 : 2;
}
