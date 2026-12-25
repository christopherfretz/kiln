//@ expect: run
//@ std: c++20
//@ module: auto_named_only=Inputs/var-template-auto-named-only.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
// WP-6004: as var-template-auto-named-only-module-run.cpp, reading the module's
// declaration image.
import auto_named_only;
#include "Inputs/var-template-auto-named-only-check.h"
