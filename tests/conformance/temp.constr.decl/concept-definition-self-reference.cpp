//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:36 error "a concept definition cannot refer to itself"
//@ diag: 11:27 note "declared here"
//@ diag: 12:56 error "a concept definition cannot refer to itself"
//@ diag: 12:27 note "declared here"
//@ diag: 13:74 error "a concept definition cannot refer to itself"
//@ diag: 13:27 note "declared here"

template<class T> concept Direct = Direct<T>;
template<class T> concept Nested = requires { requires Nested<T>; };
template<class T> concept Deep = requires { requires requires { requires Deep<T>; }; };
