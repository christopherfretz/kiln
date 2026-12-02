// WP-3963: skipped `#define` in a provenanced conditional propagates provenance
// to later `#ifndef`, and `push_macro`/`pop_macro` preserves `-U` provenance
// (spec/pp.md "Preprocessing record").
//@ expect: compile-ok
//@ strict-diags
//@ args: -U_GNU_SOURCE
//@ pp-record: skipped-define-and-push-pop-provenance.record
#ifdef _GNU_SOURCE
#define DEP_G 1
#endif
#ifndef DEP_G
int a = 1;
#endif
#pragma push_macro("_GNU_SOURCE")
#define _GNU_SOURCE 2
#pragma pop_macro("_GNU_SOURCE")
#ifdef _GNU_SOURCE
#include "never.h"
#endif
