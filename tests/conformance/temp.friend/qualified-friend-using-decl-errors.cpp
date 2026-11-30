// [namespace.udecl]/10, [temp.friend]/1: a qualified friend declaration
// cannot befriend the target of a using-declaration (both non-template
// functions and function templates, at class scope and on template
// instantiation) (WP-3806).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:27 error "cannot befriend target of using declaration"
//@ diag: 18:19 note "target of using declaration"
//@ diag: 20:12 note "using declaration"
//@ diag: 28:38 error "cannot befriend target of using declaration"
//@ diag: 24:38 note "target of using declaration"
//@ diag: 26:13 note "using declaration"
//@ diag: 36:38 error "cannot befriend target of using declaration"
//@ diag: 39:12 note "in instantiation of template class 'N2::S<int>' requested here"
//@ diag: 32:38 note "target of using declaration"
//@ diag: 34:13 note "using declaration"

namespace M { int plain(int); }
namespace A {
  using M::plain;
  class S { friend int A::plain(int); };
}

namespace M1 { template<class T> int peek(const T&); }
namespace N1 {
  using M1::peek;
  struct S {
    template<class T> friend int N1::peek(const T&);
  };
}

namespace M2 { template<class T> int peek(const T&); }
namespace N2 {
  using M2::peek;
  template<class V> struct S {
    template<class T> friend int N2::peek(const T&);
  };
}
N2::S<int> inst;
