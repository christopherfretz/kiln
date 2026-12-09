// [class.member.lookup]/6, [basic.lookup.general]/1, [namespace.udir]/6,
// [temp.names]/1: an ambiguous class-template-id used as a
// nested-name-specifier (unqualified inside a derived class with distinct
// bases, after member access, qualified via sibling inline namespaces, or
// unqualified via using-directives) is ill-formed. A member class template
// found in multiple subobjects of one base class in a non-virtual diamond is
// not ambiguous ([class.member.lookup]/6).
//@ verify
//@ args: -std=c++20

// 1. Distinct base classes: unqualified inside derived class and member access.
struct Base1 {
  template<class T> struct S { // expected-note 4 {{member found by ambiguous name lookup}} expected-note 2 {{member type 'Base1::S<int>' found by ambiguous name lookup}}
    using type = T;
    static constexpr int v = 1;
  };
};
struct Base2 {
  template<class T> struct S { // expected-note 4 {{member found by ambiguous name lookup}} expected-note 2 {{member type 'Base2::S<int>' found by ambiguous name lookup}}
    using type = T;
    static constexpr int v = 2;
  };
};
struct Deriv : Base1, Base2 {
  using U = S<int>::type; // expected-error {{member 'S' found in multiple base classes of different types}}
  int f() { return S<int>::v; } // expected-error {{member 'S' found in multiple base classes of different types}}
};
int g_dot(Deriv& d) { return d.S<int>::v; } // expected-error {{member 'S' found in multiple base classes of different types}} expected-error {{'Base1::S<int>::v' is not a member of class 'Deriv'}}
int g_arrow(Deriv* p) { return p->S<int>::v; } // expected-error {{member 'S' found in multiple base classes of different types}} expected-error {{'Base1::S<int>::v' is not a member of class 'Deriv'}}

struct DerivBases : Base1::S<int>, Base2::S<int> {};
int g_base_dot(DerivBases& d) { return d.S<int>::v; } // expected-error {{member 'S' found in multiple base classes of different types}}
int g_base_arrow(DerivBases* p) { return p->S<int>::v; } // expected-error {{member 'S' found in multiple base classes of different types}}

// 2. Sibling inline namespaces.
namespace W {
  inline namespace I1 {
    template<class T> struct S { // expected-note 2 {{candidate found by name lookup is 'W::I1::S'}}
      using type = T;
      static constexpr int v = 1;
    };
  }
  inline namespace I2 {
    template<class T> struct S { // expected-note 2 {{candidate found by name lookup is 'W::I2::S'}}
      using type = T;
      static constexpr int v = 2;
    };
  }
}
using WType = W::S<int>::type; // expected-error {{reference to 'S' is ambiguous}}
int h1() { return W::S<int>::v; } // expected-error {{reference to 'S' is ambiguous}}

// 3. Using-directives.
namespace N1 {
  template<class T> struct R { // expected-note 2 {{candidate found by name lookup is 'N1::R'}}
    using type = T;
    static constexpr int v = 1;
  };
}
namespace N2 {
  template<class T> struct R { // expected-note 2 {{candidate found by name lookup is 'N2::R'}}
    using type = T;
    static constexpr int v = 2;
  };
}
using namespace N1;
using namespace N2;
using RType = R<int>::type; // expected-error {{reference to 'R' is ambiguous}}
int h2() { return R<int>::v; } // expected-error {{reference to 'R' is ambiguous}}

// 4. Positive control: non-virtual diamond sharing a single base class.
struct A {
  template<class T> struct S {
    using type = T;
    static constexpr int v = 1;
  };
};
struct B1 : A {};
struct B2 : A {};
struct D : B1, B2 {
  using U = S<int>::type;
  int f() { return S<int>::v; }
};
int ok_qual() { return D::S<int>::v; }
using OkQualType = D::S<int>::type;

struct DB1 : A::S<int> {};
struct DB2 : A::S<int> {};
struct DD : DB1, DB2 {
  using U = S<int>::type;
  int f() { return S<int>::v; }
};
int ok_dot(DD& d) { return d.S<int>::v; }
int ok_arrow(DD* p) { return p->S<int>::v; }

// Positive control ([temp.local]/4): two specializations of one template as
// bases share the same template name when followed by `<`.
struct SameTmpl : A::S<int>, A::S<double> {
  using U = S<int>::type;
  int f() { return S<int>::v; }
};
int ok_same_tmpl_qual() { return SameTmpl::S<int>::v; }
int ok_same_tmpl_dot(SameTmpl& s) { return s.S<int>::v; }
int ok_same_tmpl_arrow(SameTmpl* s) { return s->S<int>::v; }
