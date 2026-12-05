// [cpp.pragma]: `#pragma GCC visibility push(...)` does not carry across
// a PCH boundary, so `#pragma GCC visibility pop` in the consumer is an
// unmatched pop error (WP-4099).
//@ expect: compile-fail
//@ strict-diags
//@ pch: Inputs/gcc-visibility-pch.h
//@ diag: 9:13 error "#pragma visibility pop with no matching #pragma visibility push"
void vis_fn() {}
#pragma GCC visibility pop
int main() { vis_fn(); }
