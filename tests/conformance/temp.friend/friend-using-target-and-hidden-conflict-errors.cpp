// [namespace.udecl]/10, [temp.pre]/7, [dcl.meaning.general]/2:
// - Qualified friend matching a using-declaration target through an inline
//   namespace (even when a direct sibling exists later in the namespace),
//   for both function template and non-template function forms.
// - Unqualified friend (template or non-template) in a class template (or
//   non-template class) matching a non-function, non-tag using-declaration
//   target (class template) without duplicating the error at instantiation.
// - Class-qualified friend (non-template or member function template) naming
//   a base member introduced via using-declaration (unless hidden by a
//   matching direct member).
// - Unqualified friend in a class template conflicting with a hidden friend
//   class template of a non-template class (not a class template) (WP-3825).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 48:47 error "cannot befriend target of using declaration"
//@ diag: 44:39 note "target of using declaration"
//@ diag: 46:35 note "using declaration"
//@ diag: 55:29 error "cannot befriend target of using declaration"
//@ diag: 51:21 note "target of using declaration"
//@ diag: 53:35 note "using declaration"
//@ diag: 62:34 error "cannot befriend target of using declaration"
//@ diag: 58:39 note "target of using declaration"
//@ diag: 60:13 note "using declaration"
//@ diag: 63:16 error "cannot befriend target of using declaration"
//@ diag: 58:39 note "target of using declaration"
//@ diag: 60:13 note "using declaration"
//@ diag: 66:34 error "cannot befriend target of using declaration"
//@ diag: 58:39 note "target of using declaration"
//@ diag: 60:13 note "using declaration"
//@ diag: 67:16 error "cannot befriend target of using declaration"
//@ diag: 58:39 note "target of using declaration"
//@ diag: 60:13 note "using declaration"
//@ diag: 86:18 error "cannot befriend target of using declaration"
//@ diag: 73:7 note "target of using declaration"
//@ diag: 77:13 note "using declaration"
//@ diag: 87:36 error "cannot befriend target of using declaration"
//@ diag: 74:25 note "target of using declaration"
//@ diag: 78:13 note "using declaration"
//@ diag: 95:34 error "redefinition of 'peek' as different kind of symbol"
//@ diag: 93:44 note "previous definition is here"
//@ diag: 96:16 error "redefinition of 'peek' as different kind of symbol"
//@ diag: 93:44 note "previous definition is here"

namespace M2a { template<class T> int peek(const T&); }
namespace N2a {
  inline namespace I { using M2a::peek; }
  template<class T> int peek(const T&);
  class S { template<class T> friend int N2a::peek(const T&); };
}

namespace M2c { int g(int); }
namespace N2c {
  inline namespace I { using M2c::g; }
  int g(int);
  class S { friend int N2c::g(int); };
}

namespace M3 { template<class> struct peek {}; }
namespace N3 {
  using M3::peek;
  template<class V> struct S {
    template<class T> friend int peek(const T&);
    friend int peek(int);
  };
  struct Plain {
    template<class T> friend int peek(const T&);
    friend int peek(int);
  };
}
N3::S<int> inst_n3;

struct B4 {
  int f(int);
  template<class T> int tf(T);
};
struct D4 : B4 {
  using B4::f;
  using B4::tf;
  int f(double);
};
struct D4Ok : B4 {
  using B4::f;
  int f(int);
};
struct S4 {
  friend int D4::f(int);
  template<class T> friend int D4::tf(T);
  // Positive control: direct member hides base using-declaration target.
  friend int D4Ok::f(int);
};

namespace N6 {
  struct R { template<class> friend struct peek; };
  template<class V> struct S {
    template<class T> friend int peek(const T&);
    friend int peek(int);
  };
  // Negative control: dependent hidden friend class template does not conflict.
  template<class U> struct RT { template<class> friend struct dep_peek; };
  template<class V> struct ST {
    template<class T> friend int dep_peek(const T&);
  };
}
N6::S<int> inst_n6;
