// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1: objects for which the
// definition's lookup of the first name of a member access's qualifier is final
// or finds the same (WP-5792). Every value is the one of clang 19 and 22, of g++
// 13, 14 and 16.1 except for `own_member_hides_base` (g++ 1), and what kiln gave
// before.
// By the letter of [temp.dep.type]/5.4 the name would be dependent for `this` in a class
// with a dependent base: docs/status/deviations.md.
//@ expect: run
//@ stdout: no_dependent_base=1 base_without_dependent_base=1 no_dependent_base_in_lambda=1 nested_no_dependent_base=1 in_class_with_dependent_base=1 enclosing_class_as_base=1 own_member_hides_base=2 data_member_named_N=1 function_named_N=1 typedef_first=1 concrete_specialization_as_base=1 nested_of_local_as_base=1 in_member_template=1 block_scope_alias=2 in_initializer_lambda=1 in_explicit_specialization=21 base_alias_of_enclosing_class=1 enclosing_function_lambda=1 enclosing_base_has_N=2 this_no_base=1 this_dependent_base=1 enclosing_class_object=1 current_instantiation_by_name=1 this_in_local_class=1 this_in_member_class=1 class_has_variable_N=1 same_entity_in_both=1 own_member=1 concrete_object=2 concrete_object_without_N=1 template_id_first=1 same_entity=1 injected_class_name=1 global_qualifier=1 template_parameter=1 without_specialization=1 enclosing_local_class=1 not_instantiated=3 parameter_of_own_class=1 own_class_dependent_argument=111 own_class_default_initializer=11 own_class_in_lambda=11 class_without_N=1 this_dependent_base_beside=1 this_enclosing_as_base=1 this_member_class_as_base=1 this_outer_dependent=1 friend_defined_in_class=1 unnamed_member_class=1 trailing_return=1 trailing_return_of_local=1 dependent_argument=1 outer_dependent_base=1 friend_class_template=1 union_and_enum=1 using_enum=1
extern "C" int printf(const char *, ...);

struct B1 {
  int m() { return 1; }
  static int s() { return 1; }
  int d = 1;
  template <int I> int f() { return 1; }
  operator int() { return 1; }
  enum { e = 1 };
  char (&r())[1];
};
struct B2 {
  int m() { return 2; }
  static int s() { return 2; }
  int d = 2;
  template <int I> int f() { return 2; }
  operator int() { return 2; }
  enum { e = 2 };
  char (&r())[2];
  int only() { return 2; }
};
namespace N { using B = B1; }
struct HN { struct N { using B = B2; using Only = B2; }; };
struct X : B1, B2, HN {};

namespace no_dependent_base {
template <class T> int g(T) { struct L : B1, B2 {} l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace no_dependent_base

namespace base_without_dependent_base {
template <class T> int g(T) { struct K : B1, B2 {}; struct L : K {} l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace base_without_dependent_base

namespace no_dependent_base_in_lambda {
int run() { return [](auto) { struct L : B1, B2 {} l; return l.N::B::m(); }(0); }
}  // namespace no_dependent_base_in_lambda

namespace nested_no_dependent_base {
  template <class T> int g(T) { struct L { struct M : B1, B2 {}; }; typename L::M m;
      return m.N::B::m(); }
int run() { return g(0); }
}  // namespace nested_no_dependent_base

namespace in_class_with_dependent_base {
template <class T> struct C : T { int g() { struct L : B1, B2 {} l; return l.N::B::m(); } };
int run() { return C<HN>{}.g(); }
}  // namespace in_class_with_dependent_base

namespace enclosing_class_as_base {
template <class T> struct C : B1, B2 { int g() { struct L : C {} l; return l.N::B::m(); } };
int run() { return C<int>{}.g(); }
}  // namespace enclosing_class_as_base

namespace own_member_hides_base {
template <class T> int g(T) { struct L : X {} l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace own_member_hides_base

namespace data_member_named_N {
template <class T> int g(T) { struct L : B1, B2 { T N; } l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace data_member_named_N

namespace function_named_N {
  template <class T> int g(T) { struct L : B1, B2 { int N() { return 0; } } l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace function_named_N

namespace typedef_first {
using AL = B1;
template <class T> int g(T) { struct L : B1, B2 {} l; return l.AL::m(); }
int run() { return g(0); }
}  // namespace typedef_first

namespace concrete_specialization_as_base {
template <class T> struct Z : B1, B2 {};
template <> struct Z<int> : X {};
template <class T> int g(T) { struct L : Z<char> {} l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace concrete_specialization_as_base

namespace nested_of_local_as_base {
  template <class T> int g(T) { struct L { struct M : B1, B2 {}; }; struct K : L::M {} k;
      return k.N::B::m(); }
int run() { return g(0); }
}  // namespace nested_of_local_as_base

namespace in_member_template {
  template <class T> struct A { template <class U> int g(U) { struct L : B1, B2 {} l;
      return l.N::B::m(); } };
template <> template <class U> int A<char>::g(U) { return 2; }
int run() { return A<int>{}.g(0); }
}  // namespace in_member_template

namespace block_scope_alias {
namespace M2 { using B = B2; }
template <class T> int g(T) { struct L : B1, B2 {} l; namespace N = M2; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace block_scope_alias

namespace in_initializer_lambda {
template <class T> int v = [] { struct L : B1, B2 {} l; return l.N::B::m(); }();
int run() { return v<int>; }
}  // namespace in_initializer_lambda

namespace in_explicit_specialization {
template <class T> struct A { int g() { struct L : B1, B2 {} l; return l.N::B::m(); } };
template <> int A<int>::g() { struct L : X {} l; return l.N::B::m(); }
int run() { return A<int>{}.g() * 10 + A<char>{}.g(); }
}  // namespace in_explicit_specialization

namespace base_alias_of_enclosing_class {
  template <class T> struct C : B1, B2 { using Self = C; int g() { struct L : Self {} l;
      return l.N::B::m(); } };
int run() { return C<int>{}.g(); }
}  // namespace base_alias_of_enclosing_class

namespace enclosing_function_lambda {
  template <class T> int g(T) { struct L : B1, B2 {} l; return [&](auto) { return l.N::B::m(); }(0);
      }
int run() { return g(0); }
}  // namespace enclosing_function_lambda

namespace enclosing_base_has_N {
template <class T> struct A : B1, B2 { struct I { struct C; }; struct N { using B = B2; }; };
template <class T> struct A<T>::I::C : A<T> { int g() { return this->N::B::m(); } };
int run() { return A<int>::I::C{}.g(); }
}  // namespace enclosing_base_has_N

namespace this_no_base {
template <class T> struct C : B1, B2 { int g() { return this->N::B::m(); } };
int run() { return C<int>{}.g(); }
}  // namespace this_no_base

namespace this_dependent_base {
template <class T> struct C : T { int g() { return this->N::B::m(); } };
int run() { return C<X>{}.g(); }
}  // namespace this_dependent_base

namespace enclosing_class_object {
template <class T> struct A : B1, B2 { struct I { int g(A *a) { return a->N::B::m(); } }; };
int run() { A<int> a; return A<int>::I{}.g(&a); }
}  // namespace enclosing_class_object

namespace current_instantiation_by_name {
  template <class T> struct C : B1, B2 { int g(C<T> *q) {
      return q->N::B::m() + 2 * (*this).N::B::m() - 2; } };
int run() { C<int> c; return c.g(&c); }
}  // namespace current_instantiation_by_name

namespace this_in_local_class {
  template <class T> int g(T t) { struct L : T { int h() { return this->N::B::m(); } } l;
      return l.h(); }
int run() { return g(X{}); }
}  // namespace this_in_local_class

namespace this_in_member_class {
template <class T> struct A { struct K : T { int h() { return this->N::B::m(); } }; };
int run() { return A<X>::K{}.h(); }
}  // namespace this_in_member_class

// A member that is no type or namespace is ignored ([basic.lookup.qual.general]/1).
namespace class_has_variable_N {
struct Y : B1, B2 { int N; };
template <class T> int g(T t) { struct L : T {} l; return l.N::B::m(); }
int run() { return g(Y{}); }
}  // namespace class_has_variable_N

namespace same_entity_in_both {
struct HM : B1 { struct N { using B = B1; }; }; struct Y : virtual HM {};
template <class T> int g(T t) { struct L : virtual HM, T {} l; return l.N::B::m(); }
int run() { return g(Y{}); }
}  // namespace same_entity_in_both

namespace own_member {
  template <class T> int g(T t) { struct L : T { struct N { using B = B1; }; } l;
      return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace own_member

namespace concrete_object {
template <class T> int g(T) { X y; return y.N::B::m(); }
int run() { return g(X{}); }
}  // namespace concrete_object

namespace concrete_object_without_N {
struct Y : B1, B2 {};
template <class T> int g(T) { Y y; return y.N::B::m(); }
int run() { return g(X{}); }
}  // namespace concrete_object_without_N

// `l.TB<int>::t()`: the template name is what the definition found.
namespace template_id_first {
  template <class T> struct TB { int t() { return 1; } }; struct HT { template <class T> struct TB {
      int t() { return 2; } }; }; struct Y : HT, TB<int>, HT::TB<int> {};
template <class T> int g(T t) { struct L : T {} l; return l.TB<int>::t(); }
int run() { return g(Y{}); }
}  // namespace template_id_first

namespace same_entity {
struct S { using B = B1; }; using W = S; struct Y : B1, B2 { using W = S; };
template <class T> int g(T t) { struct L : T {} l; return l.W::B::m(); }
int run() { return g(Y{}); }
}  // namespace same_entity

namespace injected_class_name {
template <class T> int g(T t) { struct L : T {} l; return l.B1::m(); }
int run() { return g(X{}); }
}  // namespace injected_class_name

namespace global_qualifier {
template <class T> int g(T t) { struct L : T {} l; return l.::N::B::m(); }
int run() { return g(X{}); }
}  // namespace global_qualifier

namespace template_parameter {
template <class T> int g(T t) { struct L : T {} l; return l.T::B1::m(); }
int run() { return g(X{}); }
}  // namespace template_parameter

namespace without_specialization {
template <class T> struct A { struct M : B1, B2 {} x; int g() { return x.N::B::m(); } };
int run() { return A<int>{}.g(); }
}  // namespace without_specialization

namespace enclosing_local_class {
  template <class T> int g(T t) { struct L : T { struct I { int h(L &o) { return o.N::B::m(); } } i;
      } l; return l.i.h(l); }
int run() { return g(X{}); }
}  // namespace enclosing_local_class

namespace not_instantiated {
template <class T> int g(T) { struct L : T {} l; return l.N::B::nosuch(); }
int run() { return 3; }
}  // namespace not_instantiated

namespace parameter_of_own_class {
template <class T> struct A { struct M : T, B1 { int h(M &o) { return o.N::B::m(); } }; };
struct Y : B2, HN {};
int run() { A<Y>::M m; return m.h(m); }
}  // namespace parameter_of_own_class

namespace own_class_dependent_argument {
  struct O1 { int m(int) { return 1; } int m(char) { return 1; } }; struct O2 { int m(int) {
      return 2; } int m(char) { return 2; } }; namespace O { using B = O1; } struct Y : O1, O2 {
      struct O { using B = O2; }; };
  template <class T> struct A { struct M : T { int h(M &o) { return o.O::B::m(0); } int k(T t) {
      return this->O::B::m(sizeof(t) ? 0 : 1); } int k2(M &o, T t) {
      return o.O::B::m(sizeof(t) ? 0 : 1); } }; };
int run() { A<Y>::M m; return m.h(m) * 100 + m.k({}) * 10 + m.k2(m, {}); }
}  // namespace own_class_dependent_argument

namespace own_class_default_initializer {
  struct O1 { int m(int) { return 1; } int m(char) { return 1; } }; struct O2 { int m(int) {
      return 2; } int m(char) { return 2; } }; namespace O { using B = O1; } struct Y : O1, O2 {
      struct O { using B = O2; }; };
  template <class T> struct A { struct M : T { T t; int v = this->O::B::m(sizeof(t) ? 0 : 1);
      int w = (*this).O::B::m(sizeof(t) ? 0 : 1); }; };
int run() { A<Y>::M m; return m.v * 10 + m.w; }
}  // namespace own_class_default_initializer

namespace own_class_in_lambda {
  template <class T> struct A { struct M : T, B1 { int h(M &o) { return [&](auto) {
      return o.N::B::m(); }(0) * 10 + [&] { return this->N::B::m(); }(); } }; };
struct Y : B2, HN {};
int run() { A<Y>::M m; return m.h(m); }
}  // namespace own_class_in_lambda

namespace class_without_N {
struct Y : B1, B2 {};
template <class T> struct A { struct M : T {}; int g(M &x) { return x.N::B::m(); } };
int run() { A<Y>::M m; return A<Y>{}.g(m); }
}  // namespace class_without_N

namespace this_dependent_base_beside {
template <class T> struct B0 {};
template <class T> struct C : B0<T>, B1, B2 { int g() { return this->N::B::m(); } };
template <> struct B0<int> : HN {};
int run() { return C<int>{}.g(); }
}  // namespace this_dependent_base_beside

namespace this_enclosing_as_base {
template <class T> struct A : B1, B2 { struct I { struct C; }; };
template <class T> struct A<T>::I::C : A<T> { int g() { return this->N::B::m(); } };
int run() { return A<int>::I::C{}.g(); }
}  // namespace this_enclosing_as_base

namespace this_member_class_as_base {
  template <class T> struct A { struct M : B1, B2 {}; struct D : M { int g() {
      return this->N::B::m(); } }; };
template <> struct A<int>::M : X {};
int run() { return A<int>::D{}.g(); }
}  // namespace this_member_class_as_base

namespace this_outer_dependent {
template <class T> struct A : T { struct I : B1, B2 { int g() { return this->N::B::m(); } }; };
int run() { return A<HN>::I{}.g(); }
}  // namespace this_outer_dependent

namespace friend_defined_in_class {
template <class T> struct A : B1, B2 { friend int g(A a) { return a.N::B::m(); } };
int run() { return g(A<int>{}); }
}  // namespace friend_defined_in_class

namespace unnamed_member_class {
template <class T> struct A { struct : B1, B2 {} u; int g() { return u.N::B::m(); } };
int run() { return A<int>{}.g(); }
}  // namespace unnamed_member_class

namespace trailing_return {
struct R1 { char c[1]; }; struct R2 { char c[2]; };
struct Q1 { R1 m(); }; struct Q2 { R2 m(); };
namespace O { using B = Q1; }
  template <class T> struct C : Q1, Q2 { auto g(T) -> decltype(this->O::B::m()); struct O {
      using B = Q2; }; };
int run() { return sizeof(C<int>{}.g(0)); }
}  // namespace trailing_return

namespace trailing_return_of_local {
struct R1 { char c[1]; }; struct R2 { char c[2]; };
struct Q1 { R1 m(); }; struct Q2 { R2 m(); };
namespace O { using B = Q1; }
  template <class T> int g(T) { struct L : Q1, Q2 { auto h(T) -> decltype(this->O::B::m());
      struct O { using B = Q2; }; }; return sizeof(L{}.h(0)); }
int run() { return g(0); }
}  // namespace trailing_return_of_local

namespace dependent_argument {
struct Q1 { int m(int) { return 1; } }; struct Q2 { int m(int) { return 2; } };
namespace O { using B = Q1; }
template <class T> int g(T t) { struct L : Q1, Q2 {} l; return l.O::B::m(t); }
int run() { return g(0); }
}  // namespace dependent_argument

namespace outer_dependent_base {
template <class T> struct A { struct M : B1, B2 {}; int g(M &x) { return x.N::B::m(); } };
int run() { A<int>::M m; return A<int>{}.g(m); }
}  // namespace outer_dependent_base

namespace friend_class_template {
template <class T> struct A { friend int h(A) { struct L : B1, B2 {} l; return l.N::B::m(); } };
int run() { return h(A<int>{}); }
}  // namespace friend_class_template

namespace union_and_enum {
enum E { e1 = 1 };
template <class T> int g(T) { union L { int i; int f() { return 1; } } l; return l.L::f(); }
int run() { return g(0); }
}  // namespace union_and_enum

namespace using_enum {
struct X2 : B1, B2 {};
template <class T> int g(T) { struct L : X2 { union { T N1; int k; }; } l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace using_enum

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(no_dependent_base);
  SHOW(base_without_dependent_base);
  SHOW(no_dependent_base_in_lambda);
  SHOW(nested_no_dependent_base);
  SHOW(in_class_with_dependent_base);
  SHOW(enclosing_class_as_base);
  SHOW(own_member_hides_base);
  SHOW(data_member_named_N);
  SHOW(function_named_N);
  SHOW(typedef_first);
  SHOW(concrete_specialization_as_base);
  SHOW(nested_of_local_as_base);
  SHOW(in_member_template);
  SHOW(block_scope_alias);
  SHOW(in_initializer_lambda);
  SHOW(in_explicit_specialization);
  SHOW(base_alias_of_enclosing_class);
  SHOW(enclosing_function_lambda);
  SHOW(enclosing_base_has_N);
  SHOW(this_no_base);
  SHOW(this_dependent_base);
  SHOW(enclosing_class_object);
  SHOW(current_instantiation_by_name);
  SHOW(this_in_local_class);
  SHOW(this_in_member_class);
  SHOW(class_has_variable_N);
  SHOW(same_entity_in_both);
  SHOW(own_member);
  SHOW(concrete_object);
  SHOW(concrete_object_without_N);
  SHOW(template_id_first);
  SHOW(same_entity);
  SHOW(injected_class_name);
  SHOW(global_qualifier);
  SHOW(template_parameter);
  SHOW(without_specialization);
  SHOW(enclosing_local_class);
  SHOW(not_instantiated);
  SHOW(parameter_of_own_class);
  SHOW(own_class_dependent_argument);
  SHOW(own_class_default_initializer);
  SHOW(own_class_in_lambda);
  SHOW(class_without_N);
  SHOW(this_dependent_base_beside);
  SHOW(this_enclosing_as_base);
  SHOW(this_member_class_as_base);
  SHOW(this_outer_dependent);
  SHOW(friend_defined_in_class);
  SHOW(unnamed_member_class);
  SHOW(trailing_return);
  SHOW(trailing_return_of_local);
  SHOW(dependent_argument);
  SHOW(outer_dependent_base);
  SHOW(friend_class_template);
  SHOW(union_and_enum);
  SHOW(using_enum);
  printf("\n");
}
