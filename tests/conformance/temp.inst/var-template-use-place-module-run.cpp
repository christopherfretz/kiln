//@ expect: run
//@ std: c++20
//@ module: use_place=Inputs/var-template-use-place.cppm
//@ skip(clang): clang 19 rejects the instantiation of the interface's `M::m<T<11>>` in the importer (clang 22 passes)
// WP-5674: as var-template-use-place-pch-run.cpp for the importer of a module
// interface.
import use_place;
#include "Inputs/var-template-use-place-check.h"
