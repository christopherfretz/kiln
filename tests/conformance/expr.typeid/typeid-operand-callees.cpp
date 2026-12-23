//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
//@ strict-diags
//@ diag: 17:46 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 23:39 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 19:57 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 24:43 note "in instantiation of function template specialization 'M::s<int>' requested here"
//@ diag: 17:46 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 25:40 note "in instantiation of function template specialization 'f<long>' requested here"
// WP-5656: the functions named by the operand of an evaluated `typeid` as an
// ellipsis argument, in a braced list and through an inheriting constructor.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
P &g(int);
int va(...);
template<class T> constexpr int f() { return T::nope; }
struct M {
    template<class T> static constexpr int s() { return T::nope; }
};
struct B { int x; constexpr B(int) : x(5) {} };
struct I : B { using B::B; };
const std::type_info &a = typeid(g(va(f<int>)));
const std::type_info &b = typeid(g(va(&M::s<int>)));
const std::type_info &c = typeid(g(int{f<long>()}));
const std::type_info &d = typeid(g(char{I(1).x}));
template<class U> void t() { (void)&typeid(g(char{I(1).x})); }
template void t<int>();
