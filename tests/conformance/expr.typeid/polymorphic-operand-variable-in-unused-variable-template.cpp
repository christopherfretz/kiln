// [temp.inst]/8, [temp.res.general]/6: a variable that an evaluated `typeid`
// names in the initializer of a variable template is needed only where the
// template is instantiated. clang 19 and 22 instantiate it at the definition
// of the template (docs/status/deviations.md, WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
//@ skip(clang): clang instantiates the variable though the variable template is never used
namespace std { class type_info { public: virtual ~type_info(); bool operator==(const type_info &) const; }; }
struct P { P(); P(int); virtual ~P(); };
template <class T, int N> P bn = T::nope;
template <class T> int v = (typeid(bn<int, 1>) == typeid(P));
