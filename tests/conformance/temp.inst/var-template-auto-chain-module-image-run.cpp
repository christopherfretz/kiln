//@ expect: run
//@ std: c++20
//@ module: auto_chain=Inputs/var-template-auto-chain.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
// WP-6511: as var-template-auto-chain-run.cpp, from a named module read through its
// declaration image.
import auto_chain;
#include "Inputs/var-template-auto-chain-check.h"
