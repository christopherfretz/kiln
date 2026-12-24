// [basic.def.odr]/15, [module.global.frag]/1, spec/modules.md §6 (WP-5893): a
// header included with and without `NDEBUG`, in a module and after its import.
// The definitions differ in the same number of tokens; each function is one
// entity and none is a redefinition.
//@ expect: run
//@ std: c++20
//@ module: td_assert_a=Inputs/td-assert-a.cppm
//@ stdout: 24 24
import td_assert_a;
#define NDEBUG
#include "Inputs/td-assert.inc"
extern "C" int printf(const char *, ...);

int main() { printf("%d %d\n", all(), from_a()); }
