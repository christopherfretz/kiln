// WP-3963, WP-3971, WP-3990: `SkippedOnce` (`#pragma once` and `#import` after
// `#include`) and `SkippedGuard` inherit provenance from `-include`, and
// conditionals inside forced-include files carry `cmdline` provenance
// (spec/pp.md "Preprocessing record").
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wno-import-preprocessor-directive-pedantic -include %{test_dir}/Inputs/forced_driver.h
//@ pp-record: forced-skip-and-import-provenance.record
#include "Inputs/forced_once.h"
#include "Inputs/forced_guard.h"
#import "Inputs/forced_plain.h"
#include "Inputs/forced_plain.h"
int ok = FORCED_COND_LIVE + forced_once_v + forced_guard_v + forced_plain_v;
