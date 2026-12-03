// An overload not yet selected while building a guide is still dependent.
// A type already resolved while building an implicit guide needs a miss
// when no guide specialization or substitution key exists at that point.
//@ std: c++20
//@ written-refs: spec-concrete-coverage.refs
template<class T> struct Box {
  template<class U> static constexpr bool valid() { return true; }
  template<class U> requires (valid<U>())
  Box(T, U) {}
};
Box b(1, 2L);

namespace n { struct S { using X = int; }; }
template<class T> struct Outer {
  template<class U> struct Inner {
    Inner(U, typename T::X) {}
  };
};
Outer<n::S>::Inner i(42, 7);
