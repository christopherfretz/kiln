//@ expect: run
//@ std: c++20
// WP-5674: [expr.typeid]/3: a glvalue of polymorphic type is evaluated, which
// odr-uses the variable, so its definition is instantiated although the code
// is not reached at run time. main provided storage without the initializer
// (WP-5656 is about the operand's other uses).
#include <typeinfo>
int made;
struct P { int id; P(int n) : id(n) { ++made; } virtual ~P() {} };
struct Q : P { using P::P; };
Q g(3);
template<int I> P &reference = g;
template<int I> P array[2] = {P(1), P(2)};
template<int I> P object = P(I);
template<int I> P named = P(I);
bool never() { return typeid(reference<1>) == typeid(P) && typeid(array<1>[1]) == typeid(P) && typeid(object<1>) == typeid(P); }
template<class T> bool never_in_template() { return typeid(object<2>) == typeid(P); }
template<class T> bool not_instantiated() { return typeid(object<3>) == typeid(P); }
unsigned long size = sizeof(typeid(named<1>));
int main(int argc, char **) {
  if (argc > 100) return never() + never_in_template<int>();
  if (made != 5) return 1;
  return typeid(reference<1>) == typeid(Q) && typeid(array<1>[1]) == typeid(P) && typeid(object<1>) == typeid(P) ? 0 : 2;
}
