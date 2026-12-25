//@ expect: run
//@ std: c++20
//@ module: start_forms=Inputs/var-template-start-forms.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
// WP-5674: as var-template-start-forms-module-run.cpp, reading the module's
// declaration image (`variable_template_starts` in
// crates/kiln_driver/tests/static_init_facts.rs checks that it is read).
import start_forms;
#include "Inputs/var-template-start-check.h"
