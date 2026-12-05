// WP-4602, [temp.param]. A friend definition that specifies a default
// template argument must be the only reachable declaration of the template.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): Clang 19 and 22 accept these redeclarations.
//@ skip(gcc): GCC accepts the ordinary redeclarations and diagnoses the deleted definition itself.
//@ diag: 25:50 error "friend function template with a default template argument must be the only declaration"
//@ diag: 24:26 note "previous declaration is here"
//@ diag: 31:42 error "friend function template with a default template argument must be the only declaration"
//@ diag: 29:50 note "previous declaration is here"
//@ diag: 37:55 error "friend function template with a default template argument must be the only declaration"
//@ diag: 34:68 note "previous declaration is here"
//@ diag: 42:58 error "friend function template with a default template argument must be the only declaration"
//@ diag: 43:10 note "in instantiation of template class 'LaterFriend::B<int>' requested here"
//@ diag: 40:62 note "previous declaration is here"
//@ diag: 49:35 error "friend function template with a default template argument must be the only declaration"
//@ diag: 48:41 note "previous declaration is here"
//@ diag: 55:26 error "friend function template with a default template argument must be the only declaration"
//@ diag: 54:50 note "previous declaration is here"

namespace Prior {
  struct S;
  template<class T> void f(S, T);
  struct S { template<class T = int> friend void f(S, T) {} };
}

namespace Later {
  struct S { template<class T = int> friend void f(S, T) {} };
}
namespace Later { template<class T> void f(S, T); }

namespace LaterInstantiation {
  template<class T> struct S { template<class U = int> friend void f(S, U) {} };
  S<int> s;
}
namespace LaterInstantiation { template<class U> void f(S<int>, U); }

namespace LaterFriend {
  template<class> struct A { template<int N = 1> friend void f(int) {} };
  A<int> a;
  template<class> struct B { template<int N> friend void f(int); };
  B<int> b;
}

namespace DelayedBody {
  struct S {
    template<class T = int> friend void f(S) {}
    template<class T> friend void f(S);
  };
}

namespace Deleted {
  struct S { template<class T = int> friend void f(S) = delete; };
  template<class T> void f(S);
}
