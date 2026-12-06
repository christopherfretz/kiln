// The PROOF world of alias-dependent-unkeyed.cpp, with the failing
// declarations in the test translation unit for the diagnostics harness.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ expect: compile-fail
//@ written-refs: alias-dependent-unkeyed-proof.refs
//@ diag: 15:33 error "class member cannot be redeclared"
//@ diag: 25:24 error "redefinition of 'choose'"

struct Fixed { using type = int; };
template<class U, class R> using A = typename R::type;
template<class U> struct S {
  A<U, Fixed> x;
  template<class V> static void f(A<U, Fixed>) {}
  template<class V> static void f(int) {}
};

template<bool> struct Choice;
template<> struct Choice<false> {
  template<class, class Second> using Select = Second;
};
template<bool B, class First, class Second>
using Select = typename Choice<B>::template Select<First, Second>;
template<class T> void choose(Select<false, T, int>) {}
template<class T> void choose(int) {}
