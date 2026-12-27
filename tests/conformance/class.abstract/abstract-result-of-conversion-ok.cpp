// [class.abstract]/3, [dcl.type.decltype]/2, [temp.res.general]: what names a
// conversion function or a function that returns an abstract class, without
// calling it for an object, is accepted (the checks of WP-5869 must not fire).
//@ std: c++20
struct Z {
  Z();
  Z(const Z &);
  virtual void f() = 0;
};
struct D : Z {
  void f();
};
struct Unused {
  operator Z();
  operator int();
};
struct ToRef {
  operator Z &();
};
struct ToDerived {
  operator D();
};
struct W {
  operator Z();
};
void ref(const Z &);

// Declared, and never called.
Z declared();
void declared_param(Z);
struct Members {
  Z result();
  void param(Z);
  static Z static_result();
};
Z (*pointer)() = declared;
Z (Members::*member_pointer)() = &Members::result;

// Another conversion function is chosen.
int chosen = Unused();

// A reference result, a derived class's result.
const Z &from_ref = ToRef();
const Z &from_derived = ToDerived();
void uses(Z &z) {
  z = ToRef();
  z = ToDerived();
  ref(ToRef());
  ref(ToDerived());
  (void)static_cast<const Z &>(ToDerived());
}

// The operand of decltype itself creates no object.
using Call = decltype(declared());
using MemberCall = decltype(Members().result());
using ConversionCall = decltype(W().operator Z());

// Never instantiated.
template <class X, class Y> void dependent() { const X &r = Y(); }
template <class X, class Y> void discarded(Y) {
  if constexpr (sizeof(X) == 1) {
    const X &r = Y();
  }
}
template void discarded<Z>(W);
