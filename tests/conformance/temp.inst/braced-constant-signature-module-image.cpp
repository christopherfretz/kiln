// braced-constant-signature-module-image-run.cpp: a specialization that
// only the importer forms still has its narrowing (400 does not fit) reported
// (WP-5599).
//@ module: bcs=Inputs/braced-constant-signature.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 13:9 error "no matching function for call to 'only'"
import bcs;
int a = only<char>(0);
int b = only<int>(0);
