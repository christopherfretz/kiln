// [namespace.def] with GNU `abi_tag` and no arguments: on a named inline
// namespace it tags with the namespace's name (`inline namespace __cxx11
// __attribute__((abi_tag)))`); on a non-inline or anonymous namespace it
// is ignored with clang's warning. The argument count
// is checked only after the subject, so none of these is "takes at least
// 1 argument" (clang `handleAbiTagAttr`; spec/abi.md §8.15, WP-3844).
// Reduced from GCC's g++.dg/abi/abi-tag12.C, abi-tag18.C and
// cpp0x/pr65558.C. Verified against clang 19 and 22.
//@ strict-diags
//@ diag: 14:33 warning "'abi_tag' attribute on anonymous namespace ignored"
//@ diag: 15:13 warning "'abi_tag' attribute on non-inline namespace ignored"
inline namespace A __attribute__((abi_tag)) { struct X {}; }
inline namespace [[gnu::abi_tag]] B { struct Y {}; }
inline namespace __attribute__((__abi_tag__)) { int w; }
namespace [[gnu::abi_tag]] C { int v; }
inline namespace A { struct X2 {}; }

int main() {
  X x;
  Y y;
  X2 x2;
  (void)x;
  (void)y;
  (void)x2;
  return w + C::v;
}
