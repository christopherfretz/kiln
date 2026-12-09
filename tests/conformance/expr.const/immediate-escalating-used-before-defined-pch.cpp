// [expr.const]/18, [dcl.constexpr]: an immediate-escalating function template
// specialization odr-used in a precompiled header before its escalating
// definition in the consumer translation unit is diagnosed identically to a
// textual include (WP-4977).
//@ expect: compile-ok
//@ std: c++23
//@ pch: Inputs/immediate-escalating-used-before-defined.h
//@ verify
//@ skip(clang): clang loads AST-file UndefinedButUsed entries only at end of TU

// expected-error@Inputs/immediate-escalating-used-before-defined.h:5 {{immediate function 'fwd<int>' used before it is defined}}
// expected-note@Inputs/immediate-escalating-used-before-defined.h:5 {{in instantiation of function template specialization 'fwd<int>' requested here}}
// expected-note@+2 {{'fwd<int>' defined here}}
// expected-note@+1 {{'fwd<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression}}
template <class T> constexpr int fwd(T) { return sq(g); }
