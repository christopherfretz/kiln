// [temp.dep.type]/1.5, /3, /5: a local class of a templated function is the
// current instantiation, and one without a dependent base cannot supply the
// first name of a member-access qualifier in a specialization. So `O::B` in
// `l.O::B::m()` is not dependent and is bound at the definition: the `B`
// found through the using-directive, not the one that `O` gets later. The
// same words behind `this->` and on an object of a class outside every
// template are the controls. GCC 14 and 16.1 agree; clang 19 and 22 agree on
// the controls and look `B` up again for the local class. WP-5661.
//@ expect: run
//@ skip(clang): clang 19 and 22 look up a qualifier on a local class object again when they instantiate
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N1 { using B = B1; }
namespace O { using namespace N1; }
struct X : B1, B2 {};
template <class T> int local(T) { struct L : B1, B2 {} l; return l.O::B::m(); }
template <class T> struct C : B1, B2 { int self() { return this->O::B::m(); } };
template <class T> int concrete(T) { return X().O::B::m(); }
namespace O { using B = B2; }
int main() {
  if (local(0) != 1) return 1;
  if (C<int>().self() != 1) return 2;
  if (concrete(0) != 1) return 3;
  return X().O::B::m() == 2 ? 0 : 4;
}
