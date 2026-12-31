// [temp.inst]/5, /8: references, pointers and a defined primary do
// not defer the body. Neither do deduced or immediate calls or an
// explicit instantiation definition.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13:48 error "invalid application of 'sizeof'"
//@ diag: 14:54 error "invalid application of 'sizeof'"
//@ diag: 16:51 error "invalid application of 'sizeof'"
//@ diag: 17:52 error "invalid application of 'sizeof'"
//@ diag: 18:54 error "invalid application of 'sizeof'"
//@ diag: 19:50 error "invalid application of 'sizeof'"
struct P;
template<class T> constexpr int ref() { return sizeof(T); }
template<class T> constexpr int ptr() { return sizeof(*T()); }
template<class T> struct Wrap { using type = T; };
template<class T> constexpr int nested() { return sizeof(typename T::type); }
template<class T> constexpr auto deduce() { return sizeof(T); }
template<class T> consteval int immediate() { return sizeof(T); }
template<class T> constexpr int force() { return sizeof(T); }
int f() { return ref<P&>(); }
int g() { return ptr<P*>(); }
int h() { return nested<Wrap<P>>(); }
int i() { return deduce<P>(); }
int j() { return immediate<P>(); }
int k() { return force<P>(); }
template int force<P>();
struct P {};
