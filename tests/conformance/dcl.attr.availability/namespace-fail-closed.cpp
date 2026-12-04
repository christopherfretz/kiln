// kiln's interim error for an `availability` attribute that names the
// target's platform on a namespace (WP-4305, until WP-4306): on each
// such opening (named, unnamed, inline; the attribute before or after
// the name; the `__availability__`, `[[clang::availability]]` and
// `[[clang::__availability__]]` spellings) and on a `#pragma clang
// attribute` that applies one to namespaces, whether or not the
// namespace is used.
// An attribute for another platform is ignored, as clang ignores it.
//@ skip(clang): kiln's interim diagnostic; clang reports the uses instead
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 28:28 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 29:28 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 30:28 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 31:60 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 32:26 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 33:20 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 34:13 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 36:45 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 39:45 warning "unused attribute 'availability' in '#pragma clang attribute push' region"
//@ diag: 40:15 note "'#pragma clang attribute push' regions ends here"
//@ diag: 41:11 error "attributes cannot be specified on namespace alias"
//@ diag: 42:26 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 43:26 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 44:13 error "'availability' attribute on a namespace is not supported yet"
//@ diag: 45:36 error "'availability' attribute on a namespace is not supported yet"
namespace a __attribute__((availability(android, unavailable))) {}
namespace b __attribute__((availability(android, introduced=21))) {}
namespace c __attribute__((__availability__(android, deprecated=24))) {}
namespace d __attribute__((availability(ios, unavailable), availability(android, obsoleted=31))) {}
namespace __attribute__((availability(android, unavailable))) {}
inline namespace [[clang::availability(android, unavailable)]] v1 {}
namespace [[clang::availability(android, unavailable)]] e {}
namespace f __attribute__((availability(ios, unavailable))) {}
#pragma clang attribute push(__attribute__((availability(android, unavailable))), apply_to=namespace)
namespace g {}
#pragma clang attribute pop
#pragma clang attribute push(__attribute__((availability(android, unavailable))), apply_to=function)
#pragma clang attribute pop
namespace __attribute__((availability(android, unavailable))) h = f;
namespace __attribute__((availability(android, unavailable))) i {}
namespace __attribute__((__availability__(android, unavailable))) j {}
namespace [[clang::__availability__(android, unavailable)]] k {}
inline namespace v2 __attribute__((availability(android, unavailable))) {}
