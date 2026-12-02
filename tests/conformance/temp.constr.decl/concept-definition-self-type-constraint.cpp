// [temp.concept], [temp.param], [expr.prim.req.compound]: a concept
// definition cannot name itself as a type-constraint.
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:56 error "a concept definition cannot refer to itself"
//@ diag: 15:27 note "declared here"
//@ diag: 16:45 error "a concept definition cannot refer to itself"
//@ diag: 16:27 note "declared here"
//@ diag: 17:34 error "a concept definition cannot refer to itself"
//@ diag: 17:27 note "declared here"
//@ diag: 18:47 error "a concept definition cannot refer to itself"
//@ diag: 18:27 note "declared here"

template<class T> concept A = requires(T t) { { t } -> A<>; };
template<class T> concept B = requires { [](B auto x) {}; };
template<class T> concept C = []<C U>() { return true; }.template operator()<T>();
template<class T> concept D = requires { [] { D auto x = 1; return x; }(); };
