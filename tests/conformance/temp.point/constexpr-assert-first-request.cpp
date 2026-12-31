// [temp.point]/7: the second use must not replace the first request.
// The assertion forces the queued definition before P is complete.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 9:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 10:12 note "in instantiation of function template specialization 'bad<P>' requested here"
// The second call can also give a recovery diagnostic.
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
void g() { bad<P>(); }
void h() { bad<P>(); }
static_assert((bad<P>(), true));
struct P {};
