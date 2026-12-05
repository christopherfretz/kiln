// WP-4554: [class.pre]/3, [basic.scope.scope]/7 and [dcl.meaning]/2.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 23:37 error "out-of-line definition of 'S' does not match any declaration in namespace 'Qualifier'"
//@ diag: 24:34 error "no member named 'v' in namespace 'Qualifier'"
//@ diag: 25:35 error "out-of-line definition of 'f' does not match any declaration in namespace 'Qualifier'"
//@ diag: 26:37 error "out-of-line definition of 'NonTemplate' does not match any declaration in namespace 'Qualifier'"
//@ diag: 29:34 error "redefinition of 'NonTemplate' as different kind of symbol"
//@ diag: 28:24 note "previous definition is here"

namespace Qualifier {
  namespace Foreign {
    template<class T> struct S;
    template<class T> extern int v;
    template<class T> void f(T);
    int NonTemplate;
  }
  using namespace Foreign;
}
Qualifier::S<int>* declared_before;

template<class T> struct Qualifier::S { int member; };
template<class T> int Qualifier::v = 1;
template<class T> void Qualifier::f(T) {}
template<class T> struct Qualifier::NonTemplate {};

namespace Direct { int NonTemplate; }
template<class T> struct Direct::NonTemplate {};
namespace Qualifier::Foreign {
  template<class T> struct S { int own; };
}
static_assert(requires(Qualifier::Foreign::S<int> s) { s.own; });
