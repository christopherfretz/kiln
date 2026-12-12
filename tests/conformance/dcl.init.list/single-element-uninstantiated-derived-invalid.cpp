// [over.ics.list]/3, [dcl.init.list]/3.2, [temp.inst]/2: the derivation
// tests of the single-element list paths (and of an _Atomic class
// initialization, an extension) instantiate the element's class, at the
// list's '{' (at the source for _Atomic); an ill-formed instantiation is
// diagnosed there and the class is derived from nothing (WP-5056). Not
// strict: clang's recovery afterwards differs (its first derivation test
// still answers by the bases of the class it failed to instantiate, so it
// reports 'no known conversion from D<long>' for 'take' and 'no matching
// constructor' for 'm'), and kiln gives no candidate notes for _Atomic.
//@ expect: compile-fail
//@ std: c++17
//@ diag: 21:47 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 24:17 note "in instantiation of template class 'D<long>' requested here"
//@ diag: 24:12 error "no matching function for call to 'take'"
//@ diag: 21:47 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 26:18 note "in instantiation of template class 'D<int>' requested here"
//@ diag: 21:47 error "type 'short' cannot be used prior to '::' because it has no members"
//@ diag: 28:30 note "in instantiation of template class 'D<short>' requested here"
//@ diag: 28:26 error "no viable conversion from 'D<short>' to '_Atomic(Meta)'"
struct Meta { int d; };
template <class T> struct D : Meta { typename T::nope y; };
extern D<long> x;
void take(Meta);
void f() { take({x}); }
extern D<int> y;
void g() { Meta m{y}; (void)m; }
extern D<short> s;
void h() { _Atomic(Meta) a = s; (void)a; }
