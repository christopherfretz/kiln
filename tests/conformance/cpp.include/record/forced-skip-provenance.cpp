// WP-3963, WP-3971: `SkippedOnce` (`#pragma once`) and `SkippedGuard` inherit
// provenance from `-include`, and conditionals inside forced-include files
// carry `cmdline` provenance (spec/pp.md "Preprocessing record").
//@ expect: compile-ok
//@ strict-diags
//@ args: -include %{test_dir}/Inputs/forced_driver.h
//@ pp-record: forced-skip-provenance.record
#include "Inputs/forced_once.h"
#include "Inputs/forced_guard.h"
int ok = FORCED_COND_LIVE + forced_once_v + forced_guard_v;
