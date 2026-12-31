// [temp.inst]/8: the immediate branch checks the body even without a call to g.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 6:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
void g() { if consteval { bad<P>(); } }
struct P {};
