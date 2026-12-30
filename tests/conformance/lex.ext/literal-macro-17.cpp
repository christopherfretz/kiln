// [lex.ext], [cpp.replace]. Reduced from real code.
//@ expect: run
//@ std: c++17
//@ args: -I%{test_dir}/Inputs/literal-suffix/ro
//@ skip(clang): the defined macro after the literal is an error by default
//@ stdout: count 0

#include "Inputs/literal-suffix/src/a.cpp"
