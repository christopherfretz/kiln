//@ expect: run
//@ std: c++20
//@ module: start_forms=Inputs/var-template-start-forms.cppm
//@ skip(clang): clang 19 rejects the instantiation of the interface's `X<21>::m` in the importer (clang 22 passes)
// WP-5674: as var-template-start-forms-run.cpp, with the templates in a
// module interface and the instantiations here.
import start_forms;
#include "Inputs/var-template-start-check.h"
