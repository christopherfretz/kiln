//@ expect: run
//@ std: c++20
// WP-5674: a default argument or default member initializer whose expression
// instantiates another template's member initializer or default argument first
// does not take over the uses made there: they count where that template is
// instantiated, whoever uses it later. The functions and variables below were
// undefined symbols.
template<int N> int f() { return N; }
template<int N> struct S { int id; S() : id(N) {} };
template<int N> S<N> v;
template<int N> struct M { static int get() { return N; } static int value; };
template<int N> int M<N>::value = N;
template<class U, int N> int defaulted(U n = f<N>() + v<N>.id) { return n; }
template<class U, int N> struct Agg { int a, b = f<N>() + v<N>.id + M<N>::get() + M<N>::value; };
template<class U, int N> struct Nested { int a, b = defaulted<U, N>() + Agg<U, N + 1>{1}.b; };
template<class U, int N> struct Ctor { int m; Ctor(int n = f<N>() + v<N>.id) : m(n) {} };
// The argument is used.
template<class U> int braced(U n = Agg<int, 1>{0}.b) { return n; }
template<class U> int parenthesized(U n = Agg<int, 3>(0).b) { return n; }
template<class U> int constructed(U n = Ctor<int, 5>().m + (new Ctor<int, 6>)->m) { return n; }
template<class U> int nested(U n = Nested<int, 7>{0}.b) { return n; }
template<class U> int dependent(U n = Agg<U, 9>(0).b + Ctor<U, 10>{}.m) { return n; }
int plain(int n = Agg<int, 11>{0}.b) { return n; }
template<class U> struct Member { int m = Agg<int, 12>{0}.b, n = Agg<int, 13>(0).b; };
// It is not, but the same template is used outside.
int unused_function(int n = Agg<int, 20>{0}.b + Ctor<int, 21>().m) { return n; }
template<class U> int unused_template(U n = Agg<int, 22>(0).b) { return n; }
struct Unused { int m = Agg<int, 23>{0}.b, n = Ctor<int, 24>().m; Unused(int) : m(0), n(0) {} };
int main() {
  if (braced<int>() != 4) return 1;
  if (parenthesized<int>() != 12) return 2;
  if (constructed<int>() != 22) return 3;
  if (nested<int>() != 14 + 32) return 4;
  if (dependent<int>() != 36 + 20) return 5;
  if (plain() != 44) return 6;
  if (Member<int>().m != 48 || Member<int>().n != 52) return 7;
  if (Agg<int, 20>{0}.b != 80 || Ctor<int, 21>().m != 42) return 8;
  if (Agg<int, 22>(0).b != 88) return 9;
  if (Agg<int, 23>{0}.b != 92 || Ctor<int, 24>().m != 48) return 10;
  return 0;
}
