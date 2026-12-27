// nothrow-trait-in-template.cpp with the templates in a precompiled
// header and their first use here (WP-5832).
//@ std: c++17
//@ expect: run
//@ pch: Inputs/nothrow-trait-in-template.h
#include "Inputs/nothrow-trait-in-template-checks.h"
int main() {}
