// [class.mem.general]/8, [class.derived.general]/2, [over.best.ics]/6,
// [dcl.init.ref]/4: inside its own member-specification a class is
// incomplete but its base-clause is known. A derivation test there answers
// by the base-clause (clang `IsDerivedFrom` on a class being defined), so a
// conversion to a base by value is chosen as a derived-to-base conversion
// and then fails (no copy constructor can bind the incomplete class), while
// the class is reference-related to no base (clang
// `CompareReferenceRelationship` needs it complete) (WP-5056). Pointer and
// pointer-to-member conversions to a base work. Matches clang 19 and 22,
// except that kiln reports `rt(self())`'s error at the call's `(` (clang:
// the argument's begin); the test pins kiln's column (63:29, clang 63:25).
//@ expect: compile-fail
//@ std: c++11
//@ strict-diags
//@ diag: 30:40 error "no viable conversion from 'D1' to 'Meta'"
//@ diag: 38:30 error "no viable conversion from 'D3' to 'Meta'"
//@ diag: 44:28 error "no viable conversion from 'D5' to 'Meta5'"
//@ diag: 62:27 error "no viable conversion from 'D' to 'Meta'"
//@ diag: 63:29 error "no viable conversion from 'D' to 'const Meta'"
//@ diag: 52:30 note "passing argument to parameter here"
//@ diag: 64:27 error "no viable conversion from 'D' to 'Meta'"
//@ diag: 65:26 error "no viable conversion from 'D' to 'Meta'"
//@ diag: 71:27 error "no viable conversion from 'DT<int>' to 'Meta'"
//@ diag: 75:15 note "in instantiation of template class 'DT<int>' requested here"
#include "Inputs/being-defined-bases.h"

// A braced list of one element initializing the base aggregate.
struct D1 : Meta {
  static D1 &self();
  static constexpr int k = sizeof(Meta{self()});
};

// The same element as an argument: the base parameter is chosen over the
// ellipsis, then its initialization fails.
struct D3 : Meta {
  static D3 &self();
  static char take(Meta); static int take(...);
  static_assert(sizeof(take({self()})) == 1, "");
};

// A base aggregate whose member is a reference to the derived class.
struct D5 : Meta5 {
  static D5 &self();
  using T = decltype(Meta5{self()});
};

// Other conversions in the body of a class with two bases.
struct Src;
struct D : Meta, Meta2 {
  static D &self();
  static char take(Meta); static int take(...);
  static char rt(const Meta &); static int rt(...);
  static char pt(const Meta *); static int pt(...);
  static char mp(int D::*); static int mp(...);
  static char t2(Meta2); static int t2(...);
  static_assert(sizeof(pt(&self())) == 1, "");
  static_assert(sizeof(mp(&Meta::d)) == 1, "");
  static_assert(sizeof(t2(self())) == 1, "");
  static_assert(!__is_convertible(D &, Meta), "");
  static_assert(!__is_convertible(D &, const Meta &), "");
  static_assert(__is_convertible(D *, Meta *), "");
  using A = decltype(take(self()));
  using B = decltype(rt(self()));
  using C = decltype(Meta(self()));
  enum { E = sizeof(take(self())) };
};

// A class template specialization being instantiated answers the same.
template <class T> struct DT : Meta {
  static DT &self();
  using A = decltype(Meta{self()});
  static const bool p = __is_convertible(DT *, Meta *);
  static const bool r = __is_convertible(DT &, const Meta &);
};
static_assert(DT<int>::p && !DT<int>::r, "");

// Complete-class contexts see the complete class: no error.
struct DF : Meta {
  static DF &self();
  static Meta m() { return self(); }
  static const Meta &r() { return self(); }
  static void g() { Meta x = self(); const Meta &y = self(); (void)x; (void)y; }
};
