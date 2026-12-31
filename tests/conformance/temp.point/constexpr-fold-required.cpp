// [temp.inst]/8: the fold of the addition reaches the call before P
// is complete. A body that returns the size is checked immediately.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 7:52 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr int size_of() { return sizeof(T); }
int use() { return size_of<P>() + 1; }
struct P {};
