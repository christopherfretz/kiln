// [temp.param]/12: reject each default in the head of a friend class
// template at the declaration, including in a dependent context (WP-4577).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): Clang accepts friend class template defaults inside class templates
//@ oracle: gcc
//@ diag: 17:19 error "default template argument not permitted on a friend template"
//@ diag: 18:15 error "default template argument not permitted on a friend template"
//@ diag: 19:36 error "default template argument not permitted on a friend template"
//@ diag: 22:21 error "default template argument not permitted on a friend template"
//@ diag: 28:19 error "default template argument not permitted on a friend template"
//@ diag: 28:51 warning "for friend template declaration is not supported; ignoring this friend declaration"
template<class> struct Model;
namespace N { template<class T> struct Q; }
template<class T> struct X {
  template <class U = int> friend class F;
  template <T v = T{}> friend struct G;
  template <template <class> class TT = Model> friend struct H;
  template<class V> struct Nested {
    // A qualified friend redeclaration consumes its own head.
    template <class U = V> friend struct N::Q;
  };
};
X<int> x;
template<class T> struct Host { template<class U> struct Member; };
template<class T> struct DeferredOwner {
  template <class U = int> friend struct Host<T>::Member;
};
