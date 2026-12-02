//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:36 error "a concept definition cannot refer to itself"
//@ diag: 15:27 note "declared here"
//@ diag: 16:56 error "a concept definition cannot refer to itself"
//@ diag: 16:27 note "declared here"
//@ diag: 17:74 error "a concept definition cannot refer to itself"
//@ diag: 17:27 note "declared here"
//@ diag: 18:33 error "a concept definition cannot refer to itself"
//@ diag: 18:27 note "declared here"
//@ diag: 19:33 error "too many template arguments for concept 'Count'"
//@ diag: 19:25 note "template is declared here"

template<class T> concept Direct = Direct<T>;
template<class T> concept Nested = requires { requires Nested<T>; };
template<class T> concept Deep = requires { requires requires { requires Deep<T>; }; };
template<class T> concept Bad = Bad<int>;
template<int I> concept Count = Count<0, 1>;
// [temp.concept]: a concept definition cannot refer to itself.
