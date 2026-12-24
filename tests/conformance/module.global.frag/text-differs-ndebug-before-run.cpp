// [basic.def.odr]/15, [module.global.frag]/1, spec/modules.md §6 (WP-5893): a
// header included with and without `NDEBUG`, in a module and before its import.
// The definitions differ in the same number of tokens; each function is one
// entity and none is a redefinition.
//@ expect: run
//@ std: c++20
//@ module: td_assert_a=Inputs/td-assert-a.cppm
//@ stdout: 24 24
#define NDEBUG
#include "Inputs/td-assert.inc"
import td_assert_a;
extern "C" int printf(const char *, ...);

int main() { printf("%d %d\n", all(), from_a()); }
