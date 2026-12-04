// clang's `availability` attribute on a using-declaration has no effect
// and warns (WP-4306); clang 22 names the `[[clang::]]` spelling with its
// scope, and points at the attribute's name.
//@ requires: clang>=22
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 12:10 warning "ISO C++ does not allow an attribute list to appear here"
//@ diag: 12:10 warning "'clang::availability' currently has no effect on a using declaration"
//@ diag: 13:34 error "'clang::availability' attribute cannot be applied to types"
namespace q { int h(); }
[[clang::availability(android, unavailable)]] using q::h;
[[deprecated]] void d() [[clang::availability(android, unavailable)]];
int u() { return q::h(); }
