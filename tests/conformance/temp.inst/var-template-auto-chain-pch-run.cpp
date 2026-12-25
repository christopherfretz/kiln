//@ expect: run
//@ std: c++20
//@ pch: Inputs/var-template-auto-chain.h
//@ args: -DX=
//@ skip(clang): clang 19/22 start the `used` reader (13) before what it reads
// WP-6511: as var-template-auto-chain-run.cpp, from a precompiled header.
#include "Inputs/var-template-auto-chain.h"
#include "Inputs/var-template-auto-chain-check.h"
