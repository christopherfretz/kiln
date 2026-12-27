// [expr.typeid]/3, [temp.inst]/8: a `typeid` that is itself in an unevaluated
// operand evaluates nothing, so the reference its operand names is not needed,
// although it is usable in constant expressions: its initializer is
// ill-formed. clang 19 and 22 agree (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(gcc): instantiates nr<1>
namespace std { class type_info { public: virtual ~type_info(); bool operator==(const type_info &) const; }; }
struct P { virtual ~P() = default; };
extern P dn;
template <int N> const P &nr = []() -> P & { static_assert(N < 0); return dn; }();
template <class T, int N> struct A { static constexpr const P &r = T::none; };
int a1 = sizeof(int{typeid(nr<1>) == typeid(P)});
int a2 = sizeof(int{typeid(nr<2>) == typeid(nr<3>)});
int a3 = sizeof(typeid(nr<4>) == typeid(P));
int a4 = sizeof(int{typeid(A<int, 5>::r) == typeid(P)});
bool a5 = noexcept(int{typeid(nr<6>) == typeid(P)});
