//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/var-template-auto-chain.h"
//@ args: -DX=
//@ skip(clang): clang 19/22 start some readers first from a header unit
// WP-6511: as var-template-auto-chain-run.cpp, from a header unit.
import "Inputs/var-template-auto-chain.h";
#include "Inputs/var-template-auto-chain-check.h"
