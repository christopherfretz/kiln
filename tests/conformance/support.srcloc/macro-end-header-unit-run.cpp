// [support.srcloc.cons], spec/ast.md §5.8 "Position" (WP-5556): macro-end-textual-run.cpp
// with the header as a header unit.
//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/macro-end-uses.h"
//@ args: -Wno-experimental-header-units
//@ stdout: u1 7:31:macro-end-uses.inc
//@ stdout: u1r 7:73:macro-end-uses.inc
//@ stdout: u2 9:11:macro-end-uses.inc
//@ stdout: u2r 9:52:macro-end-uses.inc
//@ stdout: u2h 9:79:macro-end-uses.inc
//@ stdout: u3 10:35:macro-end-uses.inc
//@ stdout: u3r 10:81:macro-end-uses.inc
//@ stdout: u4 10:115:macro-end-uses.inc
//@ stdout: h1 11:37:macro-end-uses.h
//@ stdout: h2 13:41:macro-end-uses.h
//@ stdout: h3 14:35:macro-end-uses.h
//@ stdout: h3b 15:69:macro-end-uses.h
//@ stdout: h4 16:47:macro-end-uses.h
//@ stdout: h5 17:80:macro-end-uses.h
//@ stdout: h6 11:130:macro-end-uses.inc
//@ stdout: h6i 11:161:macro-end-uses.inc
//@ stdout: h7 20:37:macro-end-uses.h
//@ stdout: h8 21:44:macro-end-uses.h
//@ stdout: u5 7:31:macro-end-uses.inc
//@ stdout: 52 1 31
import "Inputs/macro-end-uses.h";
#include "Inputs/macro-end-uses.inc"
