// WP-3963, WP-3971 (HIGH-B): provenance crosses `#include` boundaries via
// `FileFrame::base_prov` while preserving `DefSource::File`:
// - Repro 1: `#ifdef CMD / #include "cond_guard.h" / #endif / #include "cond_guard.h"`
//   gives `skipped-guard ... prov cmdline`, matching `#pragma once`'s `skipped-once`.
// - Repro 2: `#define FROM_COND_G 1` inside conditionally included `cond_guard.h`
//   gets `file prov cmdline` and propagates `prov cmdline` to `#ifdef FROM_COND_G`.
//@ expect: compile-ok
//@ strict-diags
//@ args: -DCMD=1
//@ pp-record: cond-include-provenance.record
#ifdef CMD
#include "Inputs/cond_guard.h"
#include "Inputs/cond_once.h"
#endif
#include "Inputs/cond_guard.h"
#include "Inputs/cond_once.h"
#ifdef FROM_COND_G
int ok = cond_guard_v + cond_once_v;
#endif
