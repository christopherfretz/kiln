// [dcl.attr.deprecated], [enum.udecl] (WP-4855): a using-enum-declaration
// naming an unavailable enumeration errors at namespace, class, and block
// scope, and is suppressed inside an unavailable context.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++23
//@ diag: 16:14 error "'UE' is unavailable: gone"
//@ diag: 13:49 note "'UE' has been explicitly marked unavailable here"
//@ diag: 19:14 error "'UE' is unavailable: gone"
//@ diag: 13:49 note "'UE' has been explicitly marked unavailable here"
//@ diag: 22:14 error "'UE' is unavailable: gone"
//@ diag: 13:49 note "'UE' has been explicitly marked unavailable here"
enum class __attribute__((unavailable("gone"))) UE { u };

namespace N1 {
  using enum UE;
}
struct C1 {
  using enum UE;
};
void f1() {
  using enum UE;
}
struct __attribute__((unavailable)) UnavailC {
  using enum UE;
};
__attribute__((unavailable)) void unavail_f() {
  using enum UE;
}
