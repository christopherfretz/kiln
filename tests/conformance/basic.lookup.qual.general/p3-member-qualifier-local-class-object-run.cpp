// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1.5, /5.4: the first name of a
// member access's qualifier is looked up in the object's class. A local class is the
// current instantiation in its function; with a dependent base and no such name found
// in it, the name is dependent, so the class of the instantiation decides (WP-5792).
// Objects of a local class with a dependent base: each value is the one of
// `HN::N::B`, `B2`. clang 19 and 22 agree on every value; g++ 13, 14 and 16.1
// keep what the definition found (1; `data_write` 72, `array` 2, `lambda_this` 11,
// `member_template` 11, `two_instantiations` 11), and so did kiln.
//@ expect: run
//@ stdout: dep_base=2 indirect_dep_base=2 base_of_local_base=2 member_class_as_base=2 enclosing_class_as_base=2 enclosing_class_member_base=2 base_other_template=2 base_pack=2 base_decltype=2 base_alias=2 base_other_arguments=2 base_primary_in_partial=2 base_member_template=2 nested_in_local=2 arrow=2 pointer=2 local_arrow_operator=2 data_member=2 data_write=17 static_member=2 template_id=2 conversion=2 generic_lambda=2 lambda_in_template=2 lambda_parameter_base=2 captured_object=2 two_levels=2 typedef_first=2 typedef_first_member=2 temporary=2 call_result=2 array=4 enumerator=2 enumerator_constant=2 member_template=22 template_id_later=2 injected_name_hidden=2 const_object=2 virtual_function=2 two_instantiations=21 unnamed_class=2 namespace_alias=2 overload_set=2 dependent_argument=2 auto_reference=2 auto_copy=2 decltype_object=2 base_object_in_derived=2 nested_class_object=2 virtual_base=2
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

namespace dep_base {
template <class T> int g(T) { struct L : T {} l; return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace dep_base

namespace indirect_dep_base {
template <class T> int g(T) { struct K : T {}; struct L : K {} l; return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace indirect_dep_base

namespace base_of_local_base {
  template <class T> int g(T) { struct L { struct M : T {}; }; typename L::M m; return m.N::B::m();
      }
int run() { return g(X{}); }
}  // namespace base_of_local_base

// The base is a member class that an explicit specialization can replace.
namespace member_class_as_base {
  template <class T> struct A { struct M : B1, B2 {}; int g() { struct L : M {} l;
      return l.N::B::m(); } };
template <> struct A<int>::M : X {};
int run() { return A<int>{}.g(); }
}  // namespace member_class_as_base

// The base is the enclosing class, whose own base is dependent.
namespace enclosing_class_as_base {
template <class T> struct C : T, B1, B2 { int g() { struct L : C {} l; return l.N::B::m(); } };
int run() { return C<HN>{}.g(); }
}  // namespace enclosing_class_as_base

namespace enclosing_class_member_base {
  template <class T> struct A { struct M : B1, B2 {}; struct C : M { int g() { struct L : C {} l;
      return l.N::B::m(); } }; };
template <> struct A<int>::M : X {};
int run() { return A<int>::C{}.g(); }
}  // namespace enclosing_class_member_base

namespace base_other_template {
template <class T> struct Z : B1, B2 {};
template <> struct Z<int> : X {};
template <class T> int g(T) { struct L : Z<T> {} l; return l.N::B::m(); }
int run() { return g(0); }
}  // namespace base_other_template

namespace base_pack {
template <class... T> int g(T...) { struct L : B1, B2, T... {} l; return l.N::B::m(); }
int run() { return g(HN{}); }
}  // namespace base_pack

namespace base_decltype {
template <class T> int g(T t) { struct L : decltype(t) {} l; return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace base_decltype

namespace base_alias {
template <class T> int g(T) { using U = T; struct L : U {} l; return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace base_alias

namespace base_other_arguments {
  template <class T> struct C : B1, B2 { int g() { struct L : C<T *> {} l; return l.N::B::m(); } };
template <> struct C<int *> : X {};
int run() { return C<int>{}.g(); }
}  // namespace base_other_arguments

namespace base_primary_in_partial {
template <class T> struct C : B1, B2 {};
  template <class T> struct C<T *> : B1, B2 { int g() { struct L : C<T> {} l; return l.N::B::m(); }
      };
template <> struct C<int> : X {};
int run() { return C<int *>{}.g(); }
}  // namespace base_primary_in_partial

namespace base_member_template {
  template <class T> struct A { template <class U> struct M : B1, B2 {}; int g() {
      struct L : M<int> {} l; return l.N::B::m(); } };
template <> template <> struct A<int>::M<int> : X {};
int run() { return A<int>{}.g(); }
}  // namespace base_member_template

namespace nested_in_local {
  template <class T> struct A { struct M : B1, B2 {}; int g() { struct L { struct K : M {}; };
      typename L::K k; return k.N::B::m(); } };
template <> struct A<int>::M : X {};
int run() { return A<int>{}.g(); }
}  // namespace nested_in_local

namespace arrow {
template <class T> int g(T t) { struct L : T {} l; return (&l)->N::B::m(); }
int run() { return g(X{}); }
}  // namespace arrow

namespace pointer {
template <class T> int g(T t) { struct L : T {} l; L *p = &l; return p->N::B::m(); }
int run() { return g(X{}); }
}  // namespace pointer

namespace local_arrow_operator {
  template <class T> int g(T t) { struct L : T {} l; struct P { L *p; L *operator->() { return p; }
      }; P p{&l}; return p->N::B::m(); }
int run() { return g(X{}); }
}  // namespace local_arrow_operator

namespace data_member {
template <class T> int g(T t) { struct L : T {} l; return l.N::B::d; }
int run() { return g(X{}); }
}  // namespace data_member

namespace data_write {
  template <class T> int g(T t) { struct L : T {} l; l.N::B::d = 7; return l.B1::d * 10 + l.B2::d; }
int run() { return g(X{}); }
}  // namespace data_write

namespace static_member {
template <class T> int g(T t) { struct L : T {} l; return l.N::B::s(); }
int run() { return g(X{}); }
}  // namespace static_member

namespace template_id {
template <class T> int g(T t) { struct L : T {} l; return l.N::B::template f<3>(); }
int run() { return g(X{}); }
}  // namespace template_id

namespace conversion {
template <class T> int g(T t) { struct L : T {} l; return l.N::B::operator int(); }
int run() { return g(X{}); }
}  // namespace conversion

namespace generic_lambda {
  int run() { auto f = [](auto t) { struct L : decltype(t) {} l; return l.N::B::m(); };
      return f(X{}); }
}  // namespace generic_lambda

namespace lambda_in_template {
  template <class T> int g(T t) { auto f = [](auto u) { struct L : T {} l; return l.N::B::m(); };
      return f(0); }
int run() { return g(X{}); }
}  // namespace lambda_in_template

namespace lambda_parameter_base {
  template <class T> int g(T t) { auto f = [](auto u) { struct L : decltype(u) {} l;
      return l.N::B::m(); }; return f(t); }
int run() { return g(X{}); }
}  // namespace lambda_parameter_base

namespace captured_object {
  template <class T> int g(T t) { struct L : T {} l; return [&](auto) { return l.N::B::m(); }(0); }
int run() { return g(X{}); }
}  // namespace captured_object

namespace two_levels {
  template <class T> int g(T t) { struct K : T {}; struct M : K {}; struct L : M {} l;
      return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace two_levels

namespace typedef_first {
using BB = B1; struct Y : B1, B2 { using BB = B2; };
template <class T> int g(T t) { struct L : T {} l; return l.BB::m(); }
int run() { return g(Y{}); }
}  // namespace typedef_first

namespace typedef_first_member {
using AL = B1; struct Z { using AL = B2; };
template <class T> int g(T) { struct L : T, B1, B2 {} l; return l.AL::m(); }
int run() { return g(Z{}); }
}  // namespace typedef_first_member

namespace temporary {
template <class T> int g(T t) { struct L : T {} l; return L{}.N::B::m(); }
int run() { return g(X{}); }
}  // namespace temporary

namespace call_result {
  template <class T> int g(T t) { struct L : T {} l; auto h = [&]() -> L & { return l; };
      return h().N::B::m(); }
int run() { return g(X{}); }
}  // namespace call_result

namespace array {
  template <class T> int g(T t) { struct L : T {} l; L a[2]; return a[1].N::B::m() + a->N::B::m(); }
int run() { return g(X{}); }
}  // namespace array

namespace enumerator {
template <class T> int g(T t) { struct L : T {} l; return l.N::B::e; }
int run() { return g(X{}); }
}  // namespace enumerator

namespace enumerator_constant {
  template <class T> int g(T t) { struct L : T {} l;
      constexpr int v = 0 * sizeof(l) + decltype(l)::B2::e; return l.N::B::e * v / v; }
int run() { return g(X{}); }
}  // namespace enumerator_constant

namespace member_template {
  template <class T> struct C { template <class U> int h(U) { struct L : T {} l; return l.N::B::m();
      } template <class U> int k(U) { struct L : U {} l; return l.N::B::m(); } };
int run() { return C<X>{}.h(0) * 10 + C<int>{}.k(X{}); }
}  // namespace member_template

namespace template_id_later {
  namespace Q { template <class T> struct TB { int t() { return 1; } }; } struct HT { struct Q {
      template <class T> struct TB { int t() { return 2; } }; }; };
      struct Y : HT, Q::TB<int>, HT::Q::TB<int> {};
template <class T> int g(T t) { struct L : T {} l; return l.Q::template TB<int>::t(); }
int run() { return g(Y{}); }
}  // namespace template_id_later

namespace injected_name_hidden {
struct Y : B1, B2 { using B1 = B2; };
template <class T> int g(T t) { struct L : T {} l; return l.B1::m(); }
int run() { return g(Y{}); }
}  // namespace injected_name_hidden

namespace const_object {
  struct D1 { int m() const { return 1; } }; struct D2 { int m() const { return 2; } };
      namespace O { using B = D1; } struct Y : D1, D2 { struct O { using B = D2; }; };
template <class T> int g(T t) { struct L : T {} l; const L &c = l; return c.O::B::m(); }
int run() { return g(Y{}); }
}  // namespace const_object

namespace virtual_function {
  struct V { virtual int m() { return 1; } }; struct V2 { virtual int m() { return 2; } };
      namespace O { using B = V; } struct Y : V, V2 { struct O { using B = V2; }; int m() {
      return 3; } };
template <class T> int g(T t) { struct L : T {} l; return l.O::B::m(); }
int run() { return g(Y{}); }
}  // namespace virtual_function

// One instantiation has its own `N`, the other has none.
namespace two_instantiations {
struct Y : B1, B2 {};
template <class T> int g(T) { struct L : T {} l; return l.N::B::m(); }
int run() { return g(X{}) * 10 + g(Y{}); }
}  // namespace two_instantiations

namespace unnamed_class {
template <class T> int g(T t) { struct : T {} l; return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace unnamed_class

namespace namespace_alias {
  namespace NN { using B = B1; } namespace AN = NN; struct Y : B1, B2 { struct AN { using B = B2; };
      };
template <class T> int g(T t) { struct L : T {} l; return l.AN::B::m(); }
int run() { return g(Y{}); }
}  // namespace namespace_alias

namespace overload_set {
  struct O1 { int m(int) { return 1; } int m(char) { return 1; } }; struct O2 { int m(int) {
      return 2; } int m(char) { return 2; } }; namespace O { using B = O1; } struct Y : O1, O2 {
      struct O { using B = O2; }; };
template <class T> int g(T t) { struct L : T {} l; return l.O::B::m(0); }
int run() { return g(Y{}); }
}  // namespace overload_set

namespace dependent_argument {
  struct O1 { int m(int) { return 1; } int m(char) { return 1; } }; struct O2 { int m(int) {
      return 2; } int m(char) { return 2; } }; namespace O { using B = O1; } struct Y : O1, O2 {
      struct O { using B = O2; }; operator int() { return 0; } };
template <class T> int g(T t) { struct L : T {} l; return l.O::B::m(sizeof(t) ? 0 : 1); }
int run() { return g(Y{}); }
}  // namespace dependent_argument

namespace auto_reference {
template <class T> int g(T t) { struct L : T {} l; auto &r = l; return r.N::B::m(); }
int run() { return g(X{}); }
}  // namespace auto_reference

namespace auto_copy {
template <class T> int g(T t) { struct L : T {} l; auto r = l; return r.N::B::m(); }
int run() { return g(X{}); }
}  // namespace auto_copy

namespace decltype_object {
template <class T> int g(T t) { struct L : T {} l; decltype(l) q; return q.N::B::m(); }
int run() { return g(X{}); }
}  // namespace decltype_object

namespace base_object_in_derived {
  template <class T> int g(T t) { struct K : T {}; struct L : K { int h() { K k; return k.N::B::m();
      } } l; return l.h(); }
int run() { return g(X{}); }
}  // namespace base_object_in_derived

namespace nested_class_object {
template <class T> int g(T) { struct L { struct I : T {}; I i; } l; return l.i.N::B::m(); }
int run() { return g(X{}); }
}  // namespace nested_class_object

namespace virtual_base {
  template <class T> int g(T t) { struct K : virtual T {}; struct L : virtual K {} l;
      return l.N::B::m(); }
int run() { return g(X{}); }
}  // namespace virtual_base

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(dep_base);
  SHOW(indirect_dep_base);
  SHOW(base_of_local_base);
  SHOW(member_class_as_base);
  SHOW(enclosing_class_as_base);
  SHOW(enclosing_class_member_base);
  SHOW(base_other_template);
  SHOW(base_pack);
  SHOW(base_decltype);
  SHOW(base_alias);
  SHOW(base_other_arguments);
  SHOW(base_primary_in_partial);
  SHOW(base_member_template);
  SHOW(nested_in_local);
  SHOW(arrow);
  SHOW(pointer);
  SHOW(local_arrow_operator);
  SHOW(data_member);
  SHOW(data_write);
  SHOW(static_member);
  SHOW(template_id);
  SHOW(conversion);
  SHOW(generic_lambda);
  SHOW(lambda_in_template);
  SHOW(lambda_parameter_base);
  SHOW(captured_object);
  SHOW(two_levels);
  SHOW(typedef_first);
  SHOW(typedef_first_member);
  SHOW(temporary);
  SHOW(call_result);
  SHOW(array);
  SHOW(enumerator);
  SHOW(enumerator_constant);
  SHOW(member_template);
  SHOW(template_id_later);
  SHOW(injected_name_hidden);
  SHOW(const_object);
  SHOW(virtual_function);
  SHOW(two_instantiations);
  SHOW(unnamed_class);
  SHOW(namespace_alias);
  SHOW(overload_set);
  SHOW(dependent_argument);
  SHOW(auto_reference);
  SHOW(auto_copy);
  SHOW(decltype_object);
  SHOW(base_object_in_derived);
  SHOW(nested_class_object);
  SHOW(virtual_base);
  printf("\n");
}
