// [dcl.attr.deprecated]/4, [dcl.type.elab] (WP-4995): under clang >= 22, an
// elaborated-type-specifier with a mismatched record class-key naming an
// injected-class-name diagnoses both the tag-mismatch error and deprecation on
// the class itself (see wrong-class-key-injected-clang19.cpp for clang < 22).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 15:12 warning "'B' is deprecated: b"
//@ diag: 14:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 16:3 error "use of 'B' with tag type that does not match previous declaration"
//@ diag: 14:28 note "previous use is here"
//@ diag: 16:9 warning "'B' is deprecated: b"
//@ diag: 14:10 note "'B' has been explicitly marked deprecated here"
struct [[deprecated("b")]] B {};
struct D : B {
  union B* p;
};
