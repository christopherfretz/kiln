//@ expect: run
//@ std: c++20
//@ module: auto_named_only=Inputs/var-template-auto-named-only.cppm
//@ skip(clang): clang 19/22 start `plain<3>` and its like from a module
// WP-6004: as var-template-auto-named-only-pch-run.cpp for a named module's interface
// and its importer.
import auto_named_only;
#include "Inputs/var-template-auto-named-only-check.h"
