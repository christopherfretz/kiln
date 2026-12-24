//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression -Wno-unused-value
//@ diag: 17:40 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 22:58 note "in instantiation of variable template specialization 'vr<int, 1>' requested here"
//@ diag: 19:48 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 23:69 note "in instantiation of static data member 'S<int, 2>::r' requested here"
//@ diag: 20:55 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 24:61 note "in instantiation of function template specialization 'bad<int, 3>' requested here"
//@ diag: 17:40 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 25:74 note "in instantiation of variable template specialization 'vr<int, 4>' requested here"
// The ill-formed twin of typeid-nested-requirement.cpp: a definition that an
// evaluated `typeid` of a nested requirement needs is instantiated when the
// requirement is decided ([expr.prim.req.nested]/2, [expr.const]/21) (WP-5599).
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { constexpr virtual ~P() {} };
template<class T, int N> const P &vr = T::nope;
template<class T, int N> struct S { static const P &r; };
template<class T, int N> const P &S<T, N>::r = T::nope;
template<class T, int N> constexpr int bad() { return T::nope; }
const P &fn(int);
static_assert(requires { requires (true ? true : &typeid(vr<int, 1>) != nullptr); });
static_assert(requires { requires (true ? true : &typeid(S<int, 2>::r) != nullptr); });
static_assert(requires { requires (true ? true : &typeid(fn(bad<int, 3>())) != nullptr); });
template<class T> concept C = requires { requires (true ? true : &typeid(vr<int, 4>) != nullptr); T(); };
static_assert(C<int>);
