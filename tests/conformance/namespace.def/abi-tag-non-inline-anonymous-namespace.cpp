// [namespace.def] with GNU `abi_tag`: on an anonymous namespace that is
// not inline clang's warning says "non-inline", which it checks before
// "anonymous" (clang `handleAbiTagAttr`; spec/abi.md §8.15, WP-3844).
// Verified against clang 19 and 22.
//@ strict-diags
//@ diag: 8:26 warning "'abi_tag' attribute on non-inline namespace ignored"
//@ diag: 9:13 warning "'abi_tag' attribute on non-inline namespace ignored"
namespace __attribute__((abi_tag)) { int z; }
namespace [[gnu::__abi_tag__("t")]] { int y; }
int main() { return z + y; }
