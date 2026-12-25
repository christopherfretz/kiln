// The braces of a template's non-dependent argument `{x}` reach an
// instantiation through a precompiled header ([dcl.init.list]/3.9;
// spec/ast.md §21.2): the answers are those of `template-argument-braces-run`.
//@ expect: run
//@ std: c++20
//@ pch: Inputs/template_argument_braces.h
//@ stdout: 2 1 1 2 21 1
extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d %d %d %d %d\n", copied<int>(), called<int>(), built<int>(), S<int>().member(),
         S<int>().lambda()(0), temporary<int>());
}
