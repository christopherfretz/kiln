// [cpp.include] (WP-3863): `#import` of an unguarded header prevents a
// subsequent `#include` from re-entering it (clang
// `HeaderSearch::ShouldEnterIncludeFile`).
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wno-import-preprocessor-directive-pedantic
#import "Inputs/unguarded-inline.h"
#include "Inputs/unguarded-inline.h"
int main() { return m(); }
