// [dcl.attr.deprecated]/4, [dcl.type.elab] (WP-4995): under clang < 22, an
// elaborated-type-specifier with a mismatched record class-key naming an
// injected-class-name resolves to the attribute-less implicit record and emits
// only the tag-mismatch error (see wrong-class-key-injected-clang22.cpp for
// clang >= 22).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang<22
//@ diag: 14:12 warning "'B' is deprecated: b"
//@ diag: 13:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 15:3 error "use of 'B' with tag type that does not match previous declaration"
//@ diag: 13:28 note "previous use is here"
struct [[deprecated("b")]] B {};
struct D : B {
  union B* p;
};
