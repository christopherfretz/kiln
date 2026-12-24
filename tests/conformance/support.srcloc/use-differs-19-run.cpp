// [support.srcloc.cons]/2, [intro.execution]/3, spec/ast.md §5.8
// "Position" (a)-(g) (WP-5556, WP-6073): the places where kiln takes the
// use of a default argument or default member initializer (or the end of a
// macro invocation) and clang or GCC another place, as docs/status/deviations.md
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
//@ stdout: literal 200:39 200:39
//@ stdout: literal builtin 201:66 201:66
//@ stdout: literal pointer 202:52
//@ stdout: literal mutable 203:40
//@ stdout: literal template 204:66 204:66
//@ stdout: literal argument 205:48 205:48
//@ stdout: literal class 306:55 306:55
//@ stdout: literal local 307:41 307:41
//@ stdout: new 308:3
//@ stdout: new list 309:3
//@ stdout: new macro 310:23
//@ stdout: new array 311:3
//@ stdout: new array macro 312:26
//@ stdout: new template 216:49
//@ stdout: placement 314:3
//@ stdout: placement macro 315:26
//@ stdout: placement array 316:3
//@ stdout: placement array macro 317:29
//@ stdout: call without macro 230:51
//@ stdout: split subscript 232:3
//@ stdout: split subscript variable 234:3
//@ stdout: left out 321:33 321:33
//@ stdout: left out list 322:43 322:43
//@ stdout: left out element 323:49 323:49
//@ stdout: left out member 324:47 324:47
//@ stdout: typeid 1 1
#include "Inputs/use-differs.h"
