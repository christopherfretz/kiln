// [cpp.cond]/1 (`defined`, `#ifdef`): a read of a name a volatile
// `#define` bound is direct; a stable `#ifdef` of a name no volatile file
// touches stays the same in every variant, and `defined` is not a mention,
// so a stacked name read after it stays the same too. The group of the
// diverging conditional is influenced, the conditionals around it are not
// (spec/pp.md "Shadow preprocessing").
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): kiln-only flags
//@ args: -fkiln-pp-record -fkiln-pp-shadow-volatile=%{test_dir}/Inputs/own -fkiln-pp-shadow-havoc=all
//@ pp-record: direct.record
#include "Inputs/own/x.h"
#define M 0
#pragma push_macro("M")
#define M 1
#pragma pop_macro("M")
#if defined(OWN_X)
#ifdef UNTOUCHED
#endif
#endif
#ifdef UNTOUCHED
#error taken
#endif
#if M
#error taken
#endif
