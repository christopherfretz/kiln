// WP-3963: identical `-D` redefinition of an active predefined macro keeps
// `DefSource::Predefined` provenance, and `PREDEFINE` / `CMDLINE` bits flow
// transitively through conditionals and definitions (spec/pp.md "Preprocessing
// record").
//@ expect: compile-ok
//@ strict-diags
//@ args: -D_GNU_SOURCE -DUSER_FLAG
//@ pp-record: predefine-provenance.record
#ifdef _GNU_SOURCE
#define DEP_G 1
#endif
#ifndef DEP_G
#include "own.h"
#endif
#ifdef USER_FLAG
#define DEP_U 1
#endif
#if defined(_GNU_SOURCE) && defined(USER_FLAG)
#define DEP_BOTH 1
#endif
int ok = DEP_G + DEP_U + DEP_BOTH;
