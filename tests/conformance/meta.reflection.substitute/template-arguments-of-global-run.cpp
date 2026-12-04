//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: run
//@ strict-diags
// [expr.const] and [meta.reflection.substitute]. The static initializer
// consumes the temporary vector and its reflections during constant
// evaluation and leaves a bool for code generation.
#include <meta>

using namespace std::meta;
template<info> struct Hold {};

bool equal = template_arguments_of(^^Hold<^^int>)[0] == reflect_constant(^^int);
bool unequal = template_arguments_of(^^Hold<^^int>)[0] != reflect_constant(^^long);
constinit bool distinct = template_arguments_of(^^Hold<^^long>)[0] != reflect_constant(^^int);

int main() {
  if (!equal || !unequal || !distinct)
    return 1;
  equal = false;
  return equal;
}
