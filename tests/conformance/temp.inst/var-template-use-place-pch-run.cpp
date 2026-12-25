//@ expect: run
//@ std: c++20
//@ pch: Inputs/var-template-use-place-pch.h
//@ skip(gcc): GCC instantiates what a non-type template argument in such a template names
// WP-5674: [temp.inst]/7, /11, /12 across a precompiled header: a use its
// templates and default arguments write is made where the includer
// instantiates or calls them, and one that is never instantiated is not made.
#include "Inputs/var-template-use-place-pch.h"
#include "Inputs/var-template-use-place-check.h"
