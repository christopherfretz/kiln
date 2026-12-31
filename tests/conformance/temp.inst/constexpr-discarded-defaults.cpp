// [stmt.if]/2, [temp.inst]/5: the instantiation of each default
// checks the body even if no second use ever arrives.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 9:48 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 9:48 error "invalid application of 'sizeof' to an incomplete type 'Q'"
struct P;
struct Q;
template<class T> constexpr int bad() { return sizeof(T); }
template<class T> int run(int n = bad<T>());
template<class T> struct A { int n = bad<T>(); };
void a() { if constexpr (false) run<P>(); }
void b() { if constexpr (false) { A<Q> x{}; } }
