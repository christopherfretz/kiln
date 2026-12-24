//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
// The ill-formed twin of polymorphic-operand-variable-run.cpp: a variable that
// an evaluated `typeid` names is instantiated, so an ill-formed initializer is
// an error ([expr.typeid]/3, [temp.inst]/8); in a template, once that is
// instantiated (WP-5599).
namespace std { class type_info { public: virtual ~type_info(); bool operator==(const type_info &) const; }; }
struct P { P(); P(int); virtual ~P(); };
template <class T, int N> P bn = T::nope;
template <class T, int N> struct S { static P s; };
template <class T, int N> P S<T, N>::s = T::nope;
P &id(P &);
int a1 = typeid(bn<int, 1>) == typeid(P);
int a2 = typeid(S<int, 2>::s) == typeid(P);
int a3 = typeid(id(bn<int, 3>)) == typeid(P);
template <class T> int h() { return typeid(bn<int, 4>) == typeid(P); }
int a4 = h<int>();
int k(int x = (typeid(bn<int, 5>) == typeid(P)));
int a5 = k();
