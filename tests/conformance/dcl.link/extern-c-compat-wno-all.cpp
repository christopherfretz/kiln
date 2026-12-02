// [dcl.link], -Wextern-c-compat (WP-3958): `-Wextern-c-compat` is in `-Wmost`
// (and therefore `-Wall`), so `-Wno-all` silences it, matching clang.
//@ expect: compile-ok
//@ args: -Wno-all
//@ strict-diags

extern "C" {
  struct E {};
  union U {};
  struct Z { int a[0]; };
}
