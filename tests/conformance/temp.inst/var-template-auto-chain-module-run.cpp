//@ expect: run
//@ std: c++20
//@ module: auto_chain=Inputs/var-template-auto-chain.cppm
//@ skip(clang): clang 19/22 start some readers first in a module and its importer
// WP-6511: as var-template-auto-chain-run.cpp, from a named module.
import auto_chain;
#include "Inputs/var-template-auto-chain-check.h"
