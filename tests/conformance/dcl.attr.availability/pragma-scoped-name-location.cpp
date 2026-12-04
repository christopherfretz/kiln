// `#pragma clang attribute` with a scoped `[[clang::availability(...)]]`:
// clang parses `availability` on its own, from its name, so the
// pragma's warnings about it point at `availability`, not at the
// `clang::` scope (the GNU spelling at its name too). clang 22 also
// names it 'clang::availability' and words the rule error differently
// (WP-4333); this pins clang 19's text. WP-4306.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android31
//@ requires: clang<22
//@ strict-diags
//@ diag: 18:39 warning "unused attribute 'availability' in '#pragma clang attribute push' region"
//@ diag: 19:15 note "'#pragma clang attribute push' regions ends here"
//@ diag: 20:45 warning "unused attribute 'availability' in '#pragma clang attribute push' region"
//@ diag: 21:15 note "'#pragma clang attribute push' regions ends here"
//@ diag: 22:15 error "attribute 'availability' can't be applied to 'hasType(functionType)'"
//@ diag: 22:39 warning "unused attribute 'availability' in '#pragma clang attribute push' region"
//@ diag: 23:15 note "'#pragma clang attribute push' regions ends here"
#pragma clang attribute push([[clang::availability(android, deprecated=1)]], apply_to=function)
#pragma clang attribute pop
#pragma clang attribute push(__attribute__((availability(android, deprecated=1))), apply_to=function)
#pragma clang attribute pop
#pragma clang attribute push([[clang::availability(android, deprecated=1)]], apply_to=hasType(functionType))
#pragma clang attribute pop
