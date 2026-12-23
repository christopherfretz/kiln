// [dcl.type.class.deduct], [temp.res.general]/4: before C++17 there is no
// placeholder for a deduced class type; `typename M<O>::G` names no type.
//@ std: c++14
//@ expect: compile-fail
//@ diag: 9:66 error "typename specifier refers to non-type member 'G' in 'M<Y>'"
//@ diag: 11:61 error "typename specifier refers to non-type member 'A' in 'M<Y>'"
struct Y {};
template <class O> struct M { template <class T> struct G { G(T, O) {} }; template <class T> using A = G<T>; };
template <class O, class T> int cast() { auto x = typename M<O>::G(T{}, O{}); return 0; }
int a = cast<Y, Y>();
template <class O, class T> int variable() { typename M<O>::A x(T{}, O{}); return 0; }
int b = variable<Y, Y>();
