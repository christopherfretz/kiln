// [temp.friend]/1, [dcl.meaning.general]/3, [namespace.udecl]/11,
// [basic.scope.scope]/4, /6: an unqualified friend class template in a class
// whose innermost enclosing namespace `N` holds a using-declarator of the same
// name targeting a declaration outside `N` (and outside namespaces enclosed by
// `N`) declares a new class template in `N`, which conflicts with the
// using-declarator's target (any entity kind: class template, class, enum,
// variable, function, function template, type alias, alias/variable template,
// concept, enumerator), both in non-template classes and in class templates
// (uninstantiated or instantiated). Conversely, a using-declarator in `N`
// after a friend declaration that introduced a hidden entity in `N` conflicts
// with that hidden declaration. Requested by a tooling client (WP-3761).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 87:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 86:12 note "using declaration"
//@ diag: 94:58 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 93:12 note "using declaration"
//@ diag: 98:58 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 97:12 note "using declaration"
//@ diag: 103:58 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 102:12 note "using declaration"
//@ diag: 108:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 74:10 note "target of using declaration"
//@ diag: 107:12 note "using declaration"
//@ diag: 110:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 75:8 note "target of using declaration"
//@ diag: 109:12 note "using declaration"
//@ diag: 112:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 76:7 note "target of using declaration"
//@ diag: 111:12 note "using declaration"
//@ diag: 114:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 77:8 note "target of using declaration"
//@ diag: 113:12 note "using declaration"
//@ diag: 116:41 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 78:26 note "target of using declaration"
//@ diag: 115:12 note "using declaration"
//@ diag: 118:40 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 79:9 note "target of using declaration"
//@ diag: 117:12 note "using declaration"
//@ diag: 120:41 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 80 note "target of using declaration"
//@ diag: 119:12 note "using declaration"
//@ diag: 122:41 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 81:25 note "target of using declaration"
//@ diag: 121:12 note "using declaration"
//@ diag: 124:42 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 82:29 note "target of using declaration"
//@ diag: 123:12 note "using declaration"
//@ diag: 126:43 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 75:12 note "target of using declaration"
//@ diag: 125:12 note "using declaration"
//@ diag: 132:39 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 131:16 note "using declaration"
//@ diag: 137:39 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 136:33 note "using declaration"
//@ diag: 144:41 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 141:28 note "target of using declaration"
//@ diag: 143:18 note "using declaration"
//@ diag: 150:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 73:28 note "target of using declaration"
//@ diag: 149:47 note "conflicting declaration"
//@ diag: 152:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 74:10 note "target of using declaration"
//@ diag: 151:29 note "conflicting declaration"
namespace M {
  template<class U> struct X {};
  struct C;
  enum E { EVal };
  int V;
  void F();
  template<class U> void FT(U);
  using A = int;
  template<class U> using AT = U;
  template<class U> int VT = 0;
  template<class U> concept Con = true;
}

namespace N1 {
  using M::X;
  struct S1 { template<class U> friend struct X; };
  // Recovery: `N1::X` was not entered in lookup, so `X<int>` still names `M::X`.
  X<int> ok;
}

namespace N2a {
  using M::X;
  template<class T> struct TS { template<class U> friend struct X; };
}
namespace N2b {
  using M::X;
  template<class T> struct TS { template<class U> friend struct X; };
  TS<int> inst;
}
namespace N2c {
  using M::X;
  struct Outer { struct Inner { template<class U> friend struct X; }; };
}

namespace N3 {
  using M::C;
  struct SC { template<class U> friend struct C; };
  using M::E;
  struct SE { template<class U> friend struct E; };
  using M::V;
  struct SV { template<class U> friend struct V; };
  using M::F;
  struct SF { template<class U> friend struct F; };
  using M::FT;
  struct SFT { template<class U> friend struct FT; };
  using M::A;
  struct SA { template<class U> friend struct A; };
  using M::AT;
  struct SAT { template<class U> friend struct AT; };
  using M::VT;
  struct SVT { template<class U> friend struct VT; };
  using M::Con;
  struct SCon { template<class U> friend struct Con; };
  using M::EVal;
  struct SEVal { template<class U> friend struct EVal; };
}

namespace Chain { using M::X; }
namespace N4 {
  using Chain::X;
  struct S { template<class U> friend struct X; };
}

namespace N5 {
  inline namespace I { using M::X; }
  struct S { template<class U> friend struct X; };
}

namespace Outer {
  template<class U> struct OX;
  namespace Inner {
    using Outer::OX;
    struct S { template<class U> friend struct OX; };
  }
}

namespace N6 {
  struct S1 { template<class U> friend struct X; };
  using M::X;
  struct S2 { friend struct C; };
  using M::C;
}
