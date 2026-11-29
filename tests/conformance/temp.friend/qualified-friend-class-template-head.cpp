// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: a qualified friend
// class template redeclares the target class template, so its template-head
// and requires-clause must be equivalent to the target's (outside a template,
// diagnosed at the friend declaration).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 57:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 38:19 note "previous template declaration is here"
//@ diag: 59:31 error "requires clause differs in template redeclaration"
//@ diag: 38:3 note "previous template declaration is here"
//@ diag: 61:13 error "type constraint differs in template redeclaration"
//@ diag: 38:13 note "previous template declaration is here"
//@ diag: 63:3 error "too many template parameters in template redeclaration"
//@ diag: 38:3 note "previous template declaration is here"
//@ diag: 65:22 error "template type parameter pack conflicts with previous template type parameter"
//@ diag: 38:19 note "previous template type parameter declared here"
//@ diag: 66:19 error "template type parameter conflicts with previous template type parameter pack"
//@ diag: 41:22 note "previous template type parameter pack declared here"
//@ diag: 68:18 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 39:17 note "previous non-type template parameter with type 'int' is here"
//@ diag: 70:26 error "template parameter has a different kind in template template parameter redeclaration"
//@ diag: 40:28 note "previous template template parameter is here"
//@ diag: 72:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 38:19 note "previous template declaration is here"
//@ diag: 73:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 38:19 note "previous template declaration is here"
//@ diag: 74:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 47:28 note "previous template declaration is here"
//@ diag: 76:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 46:28 note "previous template declaration is here"
//@ diag: 78:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 51:45 note "previous template declaration is here"
//@ diag: 80:29 error "template parameter has a different kind in template redeclaration"
//@ diag: 53:47 note "previous template declaration is here"
template <class T> concept C = sizeof(T) == 4;

namespace N {
  template <class U> class X;
  template <int N> class Y;
  template <template <class> class F> class Z;
  template <class... U> class P;
}
namespace NA = N;
namespace M { using N::X; }

struct O { template <class U> struct In; };
struct B { template <class U> struct In; };
struct D : B { using B::In; };

template <class T> struct E { template <class U> struct In; };
template <> struct E<int> { template <class U> struct In; };

template <class T> struct A { template <class U> struct In; };

struct S {
  // (a) kind mismatch
  template <int U> friend class N::X;
  // (b) requires-clause mismatch
  template <class U> requires C<U> friend class N::X;
  // type-constraint mismatch
  template <C U> friend class N::X;
  // arity mismatch
  template <class U, class V> friend class N::X;
  // pack vs non-pack (both directions)
  template <class... U> friend class N::X;
  template <class U> friend class N::P;
  // non-type parameter type mismatch
  template <long M> friend class N::Y;
  // template template parameter head mismatch
  template <template <int> class F> friend class N::Z;
  // through namespace alias and using-declarations
  template <int U> friend class NA::X;
  template <int U> friend class M::X;
  template <int U> friend struct D::In;
  // member class template of non-template class
  template <int U> friend struct O::In;
  // member class template of explicit specialization
  template <int U> friend struct E<int>::In;
  // member class template of implicit specialization (with template<>)
  template <> template <int U> friend struct A<int>::In;
  // valid controls with different parameter names
  template <class V> friend class N::X;
  template <class V> friend class NA::X;
  template <class V> friend class M::X;
  template <class V> friend struct O::In;
  template <class V> friend struct E<int>::In;
  template <> template <class V> friend struct A<int>::In;
};
