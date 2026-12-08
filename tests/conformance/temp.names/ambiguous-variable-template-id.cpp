// [basic.lookup.general]/1, [namespace.udir]/6, [class.member.lookup]/6:
// an ambiguous variable-template-id (unqualified via using-directives,
// qualified via sibling inline namespaces, or member lookup across distinct
// base classes, both concrete and dependent) is diagnosed once per site in
// kiln (clang emits the group twice per site). A static member variable
// template found in multiple subobjects of one base class is not ambiguous
// ([class.member.lookup]/6, [temp.pre]).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 39:19 error "reference to 'v' is ambiguous" dup(clang)
//@ diag: 35:47 note "candidate found by name lookup is 'A::v'"
//@ diag: 36:47 note "candidate found by name lookup is 'B::v'"
//@ diag: 40:37 error "reference to 'v' is ambiguous" dup(clang)
//@ diag: 35:47 note "candidate found by name lookup is 'A::v'"
//@ diag: 36:47 note "candidate found by name lookup is 'B::v'"
//@ diag: 46:22 error "reference to 'q' is ambiguous" dup(clang)
//@ diag: 43:57 note "candidate found by name lookup is 'M::I1::q'"
//@ diag: 44:57 note "candidate found by name lookup is 'M::I2::q'"
//@ diag: 47:41 error "reference to 'q' is ambiguous" dup(clang)
//@ diag: 43:57 note "candidate found by name lookup is 'M::I1::q'"
//@ diag: 44:57 note "candidate found by name lookup is 'M::I2::q'"
//@ diag: 52:20 error "member 'm' found in multiple base classes of different types" dup(clang)
//@ diag: 49:51 note "member found by ambiguous name lookup"
//@ diag: 50:51 note "member found by ambiguous name lookup"
//@ diag: 53:39 error "member 'm' found in multiple base classes of different types" dup(clang)
//@ diag: 49:51 note "member found by ambiguous name lookup"
//@ diag: 50:51 note "member found by ambiguous name lookup"
//@ diag: 55:22 error "member 'm' found in multiple base classes of different types" dup(clang)
//@ diag: 49:51 note "member found by ambiguous name lookup"
//@ diag: 50:51 note "member found by ambiguous name lookup"
//@ diag: 56:41 error "member 'm' found in multiple base classes of different types" dup(clang)
//@ diag: 49:51 note "member found by ambiguous name lookup"
//@ diag: 50:51 note "member found by ambiguous name lookup"

namespace A { template<class T> constexpr int v = 1; }
namespace B { template<class T> constexpr int v = 2; }
using namespace A;
using namespace B;
int f1() { return v<int>; }
template<class T> int f2() { return v<T>; }

namespace M {
  inline namespace I1 { template<class T> constexpr int q = 1; }
  inline namespace I2 { template<class T> constexpr int q = 2; }
}
int f3() { return M::q<int>; }
template<class T> int f3d() { return M::q<T>; }

struct L { template<class T> static constexpr int m = 1; };
struct R { template<class T> static constexpr int m = 2; };
struct D : L, R {
  int g() { return m<int>; }
  template<class T> int gd() { return m<T>; }
};
int f4() { return D::m<int>; }
template<class T> int f4d() { return D::m<T>; }

struct Base { template<class T> static constexpr int s = 1; };
struct D1 : Base {};
struct D2 : Base {};
struct E : D1, D2 {
  int ok() { return s<int>; }
  template<class T> int ok_dep() { return s<T>; }
};
int ok_qual() { return E::s<char>; }
