// [basic.link]/8, [basic.link]/15, [basic.def.odr]/11: a closure owned by a
// variable template specialization `vt<^^W<L>>` whose reflection argument
// reflects `W<L>` for a local class `L` of a non-inline function has no
// linkage (even though `W<L>` itself has linkage under [basic.link]/15,
// `^^W<L>` names a TU-local specialization, so `vt<^^W<L>>` and its closure
// are not externally visible). Odr-using an undefined `extern` function taking
// that closure type must diagnose `err_undefined_internal_type`, not accept
// silently when `type_has_external_linkage` runs `Vis` in `spec_has_linkage`
// mode (WP-4286).
//@ expect: compile-fail
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
//@ strict-diags
//@ diag: 21:15 error "function 'g()::use' is used but not defined in this translation unit, and cannot be defined in any other translation unit because its type does not have linkage"
//@ diag: 22:3 note "used here"
template <class T> struct W {};
template <decltype(^^int) R> inline auto vt = [] {};
void g() {
  struct L {};
  extern void use(decltype(vt<^^W<L>>));
  use(vt<^^W<L>>);
}
