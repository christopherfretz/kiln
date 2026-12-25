//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ defines the variables of all the functions called from main before those of the functions they call
// WP-5674: in a non-dependent expression of a template, the functions that an
// implicit conversion calls are used after all operands of the expression, in
// the order of the operands, and a member function template called through an
// object after the arguments. So the variables that the operands name are
// initialized before those that these functions name, as with clang 22 and 19.
// The order is unspecified ([basic.start.dynamic]/1), but programs see it.
extern "C" int printf(const char *, ...);
inline int order[100], count;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } };
template<class T> T v = T();
#define V(N) v<S<N>>.id
// The variable N, named by a function that is itself instantiated.
#define L(N) v<S<N + sizeof(T) - 4>>.id
template<int N, class T> struct ToInt { int a; operator int() const { return L(N) - N + a; } };
template<int N, class T> struct ToBool { int a; explicit operator bool() const { return L(N) + a; } };
template<int N, class T> struct From { int a; From(int x) : a(x + L(N) - N) {} };
template<int N> struct Members {
  int a;
  template<class T> int of(T x) { return a + x + L(N) - N; }
  template<class T> static int in(T x) { return x + L(N) - N; }
  template<class T> int operator[](T x) { return a + x + L(N) - N; }
};
int sum(int a, int b, int c = 0) { return a + b + c; }
template<int A, int B> int sum(From<A, int> a, From<B, int> b) { return a.a + b.a; }
int two(From<30, int> a, From<31, int> b) { return a.a + b.a; }
template<class U> int member() { return Members<3>{V(1)}.of(V(2)); }
template<class U> int static_member() { return Members<6>{V(4)}.in(V(5)); }
template<class U> int with_arguments() { return Members<9>{V(7)}.template of<int>(V(8)); }
template<class U> int nested() { return Members<14>{V(10)}.of(Members<13>{V(11)}.of(V(12))); }
template<class U> int subscript() { return Members<17>{V(15)}[V(16)]; }
template<class U> int logical() { return ToBool<20, int>{V(18)} && V(19); }
template<class U> int conditional() { return ToBool<24, int>{V(21)} ? V(22) : V(23); }
template<class U> int sums() { return ToInt<27, int>{V(25)} + V(26); }
template<class U> int arguments() { return two(V(28), V(29)); }
template<class U> int both() { return sum(ToInt<34, int>{V(32)}, ToInt<35, int>{V(33)}); }
int main() {
  int r = member<int>() + static_member<int>() + with_arguments<int>() + nested<int>() + subscript<int>() + logical<int>();
  r += conditional<int>() + sums<int>() + arguments<int>() + both<int>();
  for (int i = 0; i < count; ++i)
    if (order[i] != i + 1) return printf("%d is number %d\n", order[i], i), 1;
  return count != 35 ? 2 : r != 3 + 5 + 15 + 33 + 31 + 1 + 22 + 51 + 57 + 65 ? 3 : 0;
}
