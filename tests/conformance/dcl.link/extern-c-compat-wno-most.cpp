// [dcl.link], -Wextern-c-compat (WP-3958): `-Wextern-c-compat` is in `-Wmost`,
// so `-Wno-most` silences it, matching clang.
//@ expect: compile-ok
//@ args: -Wno-most
//@ strict-diags

extern "C" {
  struct E {};
  union U {};
  struct Z { int a[0]; };
}
