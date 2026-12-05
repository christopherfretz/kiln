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
struct Fields { int a, b, c; };

bool equal = template_arguments_of(^^Hold<^^int>)[0] == reflect_constant(^^int);
bool unequal = template_arguments_of(^^Hold<^^int>)[0] != reflect_constant(^^long);
constinit bool distinct = template_arguments_of(^^Hold<^^long>)[0] != reflect_constant(^^int);
unsigned long arguments = template_arguments_of(^^Hold<^^int>).size();
unsigned long members = nonstatic_data_members_of(^^Fields, access_context::current()).size();
bool three_members = nonstatic_data_members_of(^^Fields, access_context::current()).size() == 3;
constinit unsigned long constinit_args = template_arguments_of(^^Hold<^^int>).size();
thread_local unsigned long thread_args = template_arguments_of(^^Hold<^^int>).size();

int main() {
  if (!equal || !unequal || !distinct || arguments != 1 || members != 3 || !three_members ||
      constinit_args != 1 || thread_args != 1)
    return 1;
  equal = false;
  return equal;
}
