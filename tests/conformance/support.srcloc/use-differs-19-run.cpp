// [support.srcloc.cons]/2, [intro.execution]/3, spec/ast.md §5.8
// "Position" (a)-(d) (WP-5556): the places where kiln takes the use of a
// default argument or default member initializer (or the end of a macro
// invocation) and clang or GCC another place, as docs/status/deviations.md
// lists them, with their neighbours where the compilers agree. Each row
// is the constant and the run-time value, line:column. This is kiln at clang 19's level.
//@ expect: run
//@ std: c++23
//@ args: -fclang-compat=19
//@ skip(clang): kiln's documented difference
//@ stdout: capture 48:46 48:46
//@ stdout: capture macro 49:55 49:55
//@ stdout: capture loc 50:49 50:49
//@ stdout: capture line 51:0 51:0
//@ stdout: capture constructor 37:24 37:24
//@ stdout: capture argument 53:40 53:40
//@ stdout: capture loc argument 54:48 54:48
//@ stdout: capture line argument 55:0 55:0
//@ stdout: body 21:33 21:33
//@ stdout: parameter 57:45 57:45
//@ stdout: plain 58:33 58:33
//@ stdout: array 59:49 59:49
//@ stdout: long array 60:62 60:62
//@ stdout: stored array 61:50 61:50
//@ stdout: stored long array 62:59 62:59
//@ stdout: template 28:67 28:67
//@ stdout: call 34:59 34:59
//@ stdout: subscript 35:65 35:65
#include "Inputs/use-differs.h"
