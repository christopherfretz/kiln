// clang's `availability` attribute on namespace definitions (WP-4306;
// WP-4305's interim error removed), in each spelling clang accepts
// (`__attribute__((availability))`, `__attribute__((__availability__))`,
// `[[clang::availability]]`, `[[clang::__availability__]]`, `[[_Clang::]]`;
// before or after the name; inline and unnamed namespaces; a namespace
// alias rejects it) and from `#pragma clang attribute`: a use of the
// namespace (a nested-name-specifier, a using-directive) is diagnosed as
// for any declaration. Only the namespace's latest opening counts, and an
// unavailable namespace is an unavailable context for its members.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 47:11 error "attributes cannot be specified on namespace alias"
//@ diag: 59:19 warning "'c' is deprecated: first deprecated in Android 24"
//@ diag: 38:11 note "'c' has been explicitly marked deprecated here"
//@ diag: 60:11 error "'a' is unavailable: not available on Android"
//@ diag: 36:11 note "'a' has been explicitly marked unavailable here"
//@ diag: 60:25 error "'d' is unavailable: obsoleted in Android 30"
//@ diag: 39:11 note "'d' has been explicitly marked unavailable here"
//@ diag: 60:40 warning "'e' is deprecated: first deprecated in Android 29"
//@ diag: 42:59 note "'e' has been explicitly marked deprecated here"
//@ diag: 60:54 warning "'g' is deprecated: first deprecated in Android 1"
//@ diag: 45:11 note "'g' has been explicitly marked deprecated here"
//@ diag: 60:61 error "'i' is unavailable: not available on Android"
//@ diag: 48:63 note "'i' has been explicitly marked unavailable here"
//@ diag: 60:68 error "'j' is unavailable: not available on Android"
//@ diag: 49:67 note "'j' has been explicitly marked unavailable here"
//@ diag: 60:75 error "'k' is unavailable: not available on Android"
//@ diag: 50:61 note "'k' has been explicitly marked unavailable here"
//@ diag: 60:86 error "'l' is unavailable: not available on Android"
//@ diag: 52:58 note "'l' has been explicitly marked unavailable here"
//@ diag: 60:93 error "'m' is unavailable: not available on Android"
//@ diag: 53:53 note "'m' has been explicitly marked unavailable here"
//@ diag: 61:17 error "'o' is unavailable: not available on Android"
//@ diag: 57:11 note "'o' has been explicitly marked unavailable here"
namespace a __attribute__((availability(android, unavailable))) { int x; }
namespace b __attribute__((availability(android, introduced=21))) { int x; }
namespace c __attribute__((__availability__(android, deprecated=24))) { int x; }
namespace d __attribute__((availability(ios, unavailable), availability(android, obsoleted=30))) { int x; }
namespace __attribute__((availability(android, unavailable))) { int y; }
inline namespace [[clang::availability(android, unavailable)]] v1 { int z; }
namespace [[clang::availability(android, deprecated=29)]] e { int x; }
namespace f __attribute__((availability(ios, unavailable))) { int x; }
#pragma clang attribute push(__attribute__((availability(android, deprecated=1))), apply_to=namespace)
namespace g { int x; }
#pragma clang attribute pop
namespace __attribute__((availability(android, unavailable))) h = f;
namespace __attribute__((availability(android, unavailable))) i { int x; }
namespace __attribute__((__availability__(android, unavailable))) j { int x; }
namespace [[clang::__availability__(android, unavailable)]] k { int x; }
inline namespace v2 __attribute__((availability(android, unavailable))) { int w; }
namespace [[_Clang::availability(android, unavailable)]] l { int x; }
namespace [[clang::availability(ios, unavailable)]] m __attribute__((availability(android, unavailable))) { int x; }
namespace n __attribute__((availability(android, unavailable))) { int x; }
namespace n { int y; }
namespace o { int x; }
namespace o __attribute__((availability(android, unavailable))) { int y = x; }
int use() {
  using namespace c;
  return a::x + b::x + d::x + y + z + e::x + f::x + g::x + i::x + j::x + k::x + w + l::x + m::x
      + n::x + o::x;
}
