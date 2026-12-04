// The arguments of clang's `availability` attribute (WP-4306; clang
// `ParseAvailabilityAttribute` / `ParseVersionTuple`): a platform, then
// changes; a syntax error drops the attribute. Versions are one number
// token with `.` or `_` separators; `0` and `0.0` are errors; `NA`
// makes `introduced` unavailable and `deprecated` nothing; `message`
// ends the list; `unavailable` overrides the versions; `environment` is
// an error in C++ (the attribute still applies); unknown platforms,
// `xros`, and Swift and Fuchsia misuse warn.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 45:39 error "expected a platform name, e.g., 'macos'"
//@ diag: 46:46 error "expected ','"
//@ diag: 47:48 error "expected 'introduced', 'deprecated', or 'obsoleted'"
//@ diag: 48:48 error "'retired' is not an availability stage; use 'introduced', 'deprecated', or 'obsoleted'"
//@ diag: 49:62 error "redundant 'introduced' availability change; only the last specified change will be used"
//@ diag: 50:59 warning "use same version number separators '_' or '.'; as in 'major[.minor[.subminor]]'"
//@ diag: 51:60 error "version number must have non-zero major, minor, or sub-minor version"
//@ diag: 52:62 error "version number must have non-zero major, minor, or sub-minor version"
//@ diag: 53:56 error "expected string literal for optional message in 'availability' attribute"
//@ diag: 54:60 error "expected ')'"
//@ diag: 54:39 note "to match this '('"
//@ diag: 55:60 error "expected a version of the form 'major[.minor[.subminor]]'"
//@ diag: 56:60 error "expected '=' after 'introduced'"
//@ diag: 57:49 warning "'unavailable' availability overrides all other availability information"
//@ diag: 60:40 warning "unknown platform 'windows' in availability macro"
//@ diag: 61:27 warning "only 'unavailable' and 'deprecated' are supported for Swift availability"
//@ diag: 62:27 warning "Fuchsia API Level prohibits specifying a minor or sub-minor version"
//@ diag: 63:61 error "unexpected parameter 'environment' in availability attribute, not permitted in C/C++"
//@ diag: 64:57 error "redundant 'strict' availability change; only the last specified change will be used"
//@ diag: 66:61 error "expected string literal for optional message in 'availability' attribute"
//@ diag: 67:60 error "expected a version of the form 'major[.minor[.subminor]]'"
//@ diag: 68:40 warning "unknown platform 'xros' in availability macro"
//@ diag: 73:69 error "version number must have non-zero major, minor, or sub-minor version"
//@ diag: 76:78 error "'p13' is unavailable: not available on Android"
//@ diag: 57:6 note "'p13' has been explicitly marked unavailable here"
//@ diag: 76:85 error "'p14' is unavailable: not available on Android"
//@ diag: 58:6 note "'p14' has been explicitly marked unavailable here"
//@ diag: 77:24 error "'p19' is unavailable: not available on Android"
//@ diag: 63:6 note "'p19' has been explicitly marked unavailable here"
//@ diag: 77:38 warning "'p21' is deprecated: first deprecated in Android 10.1"
//@ diag: 65:6 note "'p21' has been explicitly marked deprecated here"
//@ diag: 77:87 warning "'p28' is deprecated: first deprecated in Android 29 - r"
//@ diag: 72:6 note "'p28' has been explicitly marked deprecated here"
void p1() __attribute__((availability(1, unavailable)));
void p2() __attribute__((availability(android)));
void p3() __attribute__((availability(android, 3)));
void p4() __attribute__((availability(android, retired=3)));
void p5() __attribute__((availability(android, introduced=1, introduced=2)));
void p6() __attribute__((availability(android, introduced=1.2_3)));
void p7() __attribute__((availability(android, introduced=0)));
void p8() __attribute__((availability(android, introduced=0.0)));
void p9() __attribute__((availability(android, message=foo)));
void p10() __attribute__((availability(android, message="m", unavailable)));
void p11() __attribute__((availability(android, introduced=x)));
void p12() __attribute__((availability(android, introduced 3)));
void p13() __attribute__((availability(android, unavailable, introduced=3)));
void p14() __attribute__((availability(android, introduced=NA)));
void p15() __attribute__((availability(android, deprecated=NA)));
void p16() __attribute__((availability(windows, unavailable)));
void p17() __attribute__((availability(swift, introduced=1)));
void p18() __attribute__((availability(fuchsia, introduced=1.2)));
void p19() __attribute__((availability(android, environment=compute, unavailable)));
void p20() __attribute__((availability(android, strict, strict, introduced=20)));
void p21() __attribute__((availability(android, deprecated=10_1)));
void p22() __attribute__((availability(android, replacement=3)));
void p23() __attribute__((availability(android, deprecated=1.2.3.4)));
void p24() __attribute__((availability(xros, unavailable)));
void p25() __attribute__((availability(macosx, unavailable)));
void p26() __attribute__((availability(swift, unavailable)));
void p27() __attribute__((availability(android, deprecated=0.0.0)));
void p28() __attribute__((availability(android, deprecated=29, replacement="q", message="r")));
void p29() __attribute__((availability(android, obsoleted=4294967296)));
void p30() __attribute__((availability(fuchsia, introduced=3)));
int use() {
  p1(); p2(); p3(); p4(); p5(); p6(); p7(); p8(); p9(); p10(); p11(); p12(); p13(); p14(); p15();
  p16(); p17(); p18(); p19(); p20(); p21(); p22(); p23(); p24(); p25(); p26(); p27(); p28(); p29();
  p30();
  return 0;
}
