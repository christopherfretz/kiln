// The braces of a template's non-dependent argument `{x}` reach an
// instantiation through a module file ([dcl.init.list]/3.9;
// spec/ast.md §21.2): the answers are those of `template-argument-braces-run`.
// The second module has a declaration image (`--bmi-kind 2`).
//@ expect: run
//@ std: c++20
//@ module: template_argument_braces=Inputs/template_argument_braces.cppm
//@ module: template_argument_braces_calls=Inputs/template_argument_braces_calls.cppm
//@ stdout: 2 1 1 2 21 1 | 1 1 2 12
import template_argument_braces;
import template_argument_braces_calls;
extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d %d %d %d %d | ", copied<int>(), called<int>(), built<int>(), S<int>().member(),
         S<int>().lambda()(0), temporary<int>());
  printf("%d %d %d %d\n", calls::called<int>(), calls::built<int>(), calls::copied<int>(),
         calls::S<int>().member());
}
