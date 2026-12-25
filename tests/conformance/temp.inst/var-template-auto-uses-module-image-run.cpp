//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 21 31 32 33 34 35 36 37 38 | 1 2 3 4 5 6 7 8 9 10 11 12 13! 14 15 16 17 18 19 20 .
//@ module: auto_uses=Inputs/var-template-auto-uses.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
// WP-6004: as var-template-auto-uses-module-run.cpp with declaration images on.
import auto_uses;
#include "Inputs/var-template-auto-uses-check.h"
