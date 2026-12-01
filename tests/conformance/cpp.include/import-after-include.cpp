// [cpp.include] (WP-3863): `#import` enters a file at most once, counting
// prior `#include` entries of an unguarded header (clang
// `HeaderSearch::ShouldEnterIncludeFile`), and marks the file imported so a
// subsequent `#include` skips it too.
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wno-import-preprocessor-directive-pedantic
#include "Inputs/unguarded-inline.h"
#import "Inputs/unguarded-inline.h"
#include "Inputs/unguarded-inline.h"
int main() { return m(); }
