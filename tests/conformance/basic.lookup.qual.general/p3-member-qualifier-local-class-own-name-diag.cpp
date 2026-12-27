// [class.member.lookup]/4: a member that a local class declares itself hides the
// members of its dependent base, so `N` of `l.N::Q::m()` is `L::N` in every
// instantiation, and `L::N` has no `Q`. No valid specialization can be generated:
// ill-formed, no diagnostic required ([temp.res.general]/6). kiln diagnoses it at
// the definition, as it did before WP-5792; clang 19 and 22 and g++ 13, 14 and
// 16.1 do so only at an instantiation.
//@ skip(clang): diagnosed only when the template is instantiated
//@ expect: compile-fail
//@ diag: 15 error "no member named 'Q' in "
struct Base { int m(); };
template <class T> void f() {
  struct L : T, Base { struct N { using B = Base; }; };
  L l;
  l.N::B::m();
  l.N::Q::m();
}
