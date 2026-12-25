//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ 13 and 14 define what template arguments name before the other uses of some of these expressions
// WP-5674: within one non-dependent expression of a template, the variables
// that the operands name are defined, and so initialized, before those that
// the called member, constructor, operator function, allocation function or a
// default argument names, as with clang 22 and 19. The order is unspecified
// ([basic.start.dynamic]/1), but programs see it.
extern "C" int printf(const char *, ...);
inline int order[100], count;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } template<auto *P> int plus() { return id + P->id; } };
template<class T> T v = T();
#define V(N) v<S<N>>.id
#define H(N) h<&v<S<N>>>()
template<auto *P> int h() { return P->id; }
struct B {
  int a, b;
  int sum() const { return a + b; }
  B operator+(B o) const { return {a + o.a, b + o.b}; }
};
template<int N> struct Defaults { int a, b; Defaults(int x, int y = V(N)) : a(x), b(y) {} int with(int x = V(N + 1)) { return a + x; } };
template<int N> struct Bodies {
  int a;
  Bodies(int x) : a(x + V(N)) {}
  int member() { return a + V(N + 1); }
};
template<class U> int member_call() { return B{V(1), H(2)}.sum(); }
template<class U> int template_member() { return v<S<3>>.template plus<&v<S<4>>>() + V(5); }
template<class U> int operator_call() { return (B{V(6), H(7)} + B{V(8), H(9)}).a; }
template<class U> int default_argument() { return Defaults<11>(V(10)).a + V(12) - 12 + 12; }
template<class U> int two_defaults() { return Defaults<14>(H(13)).with() + V(16); }
template<class U> int bodies() { return Bodies<18>(V(17)).member() + V(20); }
template<class U> int allocated() { return (new Bodies<22>(H(21)))->a + V(24); }
// A default member initializer: with the constructor that uses it, which is
// not called for `Unused`.
template<class U> struct Member { int a = V(25) + H(26), b = H(27); Member() {} };
template<class U> struct Unused { int a = H(99); Unused() {} Unused(int) : a(0) {} };
template<class U> int member_initializer() { return Member<U>().b + Unused<U>(1).a; }
int main() {
  int r = member_call<int>() + template_member<int>() + operator_call<int>() + default_argument<int>() + two_defaults<int>();
  r += bodies<int>() + allocated<int>() + member_initializer<int>();
  // The default arguments of `Defaults<11>` and `Defaults<14>`, which are not
  // dependent in the templates that use them, come first.
  int want[] = {11, 14, 15, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 13, 16, 17, 18, 19, 20, 21, 22, 24, 25, 26, 27};
  for (int i = 0; i < count; ++i)
    if (i >= 26 || order[i] != want[i]) return printf("%d is number %d\n", order[i], i), 1;
  return count != 26 ? 2 : r != 263 ? 3 : 0;
}
