// [temp.inst]/5, /8: a constant evaluation cannot wait. A runtime
// call that never gets its definition is still diagnosed.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:52 error "invalid application of 'sizeof' to an incomplete type 'A'"
//@ diag: 12:22 note "in instantiation of function template specialization 'size_of<A>' requested here"
//@ diag: 11:52 error "invalid application of 'sizeof' to an incomplete type 'B'"
//@ diag: 15:22 note "in instantiation of function template specialization 'size_of<B>' requested here"
struct A;
struct B;
template<class T> constexpr int size_of() { return sizeof(T); }
int early() { return size_of<A>(); }
static_assert(size_of<A>() == 1);
struct A {};
int never() { return size_of<B>(); }
