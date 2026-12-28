// [expr.typeid]/3, [temp.inst]/4, /8, [dcl.fct.default]/5, /9: a variable that
// is named by an evaluated `typeid` of an expression that nothing evaluates is
// not needed, and its ill-formed initializer is no error: a default argument
// that no call uses, a default member initializer that no constructor uses,
// and a template that is not instantiated (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
//@ skip(gcc): GCC instantiates what the default argument of a function that is not a template names where it is written
namespace std { class type_info { public: virtual ~type_info(); bool operator==(const type_info &) const; }; }
struct P { P(); P(int); virtual ~P(); };
template <class T, int N> P bn = T::nope;

int f(int x = (typeid(bn<int, 1>) == typeid(P)));
struct A { int f(int x = (typeid(bn<int, 2>) == typeid(P))); };
auto l = [](int x = (typeid(bn<int, 3>) == typeid(P))) { return x; };
struct B { int x = (typeid(bn<int, 4>) == typeid(P)); };
B b{1};
int u1 = f(1), u2 = A().f(1), u3 = l(1);

template <class T> int h() { return typeid(bn<int, 5>) == typeid(P); }
template <class T> struct C {
  int x = (typeid(bn<int, 6>) == typeid(P));
  int f(int y = (typeid(bn<int, 7>) == typeid(P)));
  int g() { return typeid(bn<int, 8>) == typeid(P); }
  static inline int s = (typeid(bn<int, 9>) == typeid(P));
};
C<int> u4{1};
template <class T> int d() {
  if constexpr (false) return typeid(bn<int, 10>) == typeid(P);
  return sizeof(int{typeid(bn<int, 11>) == typeid(P)});
}
int u5 = d<int>();
