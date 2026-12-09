// [dcl.attr.deprecated]/4 (WP-4995): an `unavailable` class, enumeration, or
// alias used as a nested-name-specifier component is diagnosed as an error at
// its `::`, including through dependent nested-name-specifiers; suppressed in
// an `unavailable` context and in out-of-line definitions of its own members,
// but not in a `[[deprecated]]` context.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 37:7 error "'UOuter' is unavailable: uouter"
//@ diag: 23:47 note "'UOuter' has been explicitly marked unavailable here"
//@ diag: 38:16 error "'UOuter' is unavailable: uouter"
//@ diag: 23:47 note "'UOuter' has been explicitly marked unavailable here"
//@ diag: 39:12 error "'UE' is unavailable: uen"
//@ diag: 33:42 note "'UE' has been explicitly marked unavailable here"
//@ diag: 39:14 error "'ua' is unavailable: uen"
//@ diag: 33:42 note "'UE' has been explicitly marked unavailable here"
//@ diag: 40:7 error "'UAlias' is unavailable: ual"
//@ diag: 35:7 note "'UAlias' has been explicitly marked unavailable here"
//@ diag: 47:9 error "'UOuter' is unavailable: uouter"
//@ diag: 23:47 note "'UOuter' has been explicitly marked unavailable here"
//@ diag: 55:18 error "'UIn' is unavailable: uin"
//@ diag: 58:27 note "in instantiation of function template specialization 'dep_unavail<Host>' requested here"
//@ diag: 52:46 note "'UIn' has been explicitly marked unavailable here"
struct __attribute__((unavailable("uouter"))) UOuter {
  struct M {};
  struct OutM;
  static int x;
  static void f();
};
struct UOuter::OutM {};
int UOuter::x = 0;
void UOuter::f() {}

enum __attribute__((unavailable("uen"))) UE { ua };
struct Plain { struct M {}; };
using UAlias __attribute__((unavailable("ual"))) = Plain;

UOuter::M um;
int ux = UOuter::x;
int ue = UE::ua;
UAlias::M uam;

__attribute__((unavailable)) void unavail_ctx() {
  UOuter::M m;
  (void)m;
}
[[deprecated]] void dep_ctx() {
  UOuter::M m;
  (void)m;
}

struct Host {
  struct __attribute__((unavailable("uin"))) UIn { struct Leaf {}; };
};
template<class T> void dep_unavail() {
  typename T::UIn::Leaf l;
  (void)l;
}
void call_dep_unavail() { dep_unavail<Host>(); }
