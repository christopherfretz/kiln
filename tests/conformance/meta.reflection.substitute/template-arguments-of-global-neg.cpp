//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:6 error "'global' is initialized with a consteval-only value but is not declared 'constexpr'"
//@ diag: 20:15 error "'local' is initialized with a consteval-only value but is not declared 'constexpr'"
//@ diag: 24:5 error "'box' is initialized with a consteval-only value but is not declared 'constexpr'"
//@ diag: 25:16 error "'checked' is initialized with a consteval-only value but is not declared 'constexpr'"
//@ diag: 26:19 error "'thread' is initialized with a consteval-only value but is not declared 'constexpr'"
// [expr.const.const]. Evaluating the initializer as a whole may consume
// the vector, but still cannot leave an immediate object in a non-constexpr variable.
#include <meta>
using namespace std::meta;
template<info> struct Hold {};

info global = template_arguments_of(^^Hold<^^int>)[0];

void use() {
  static info local = template_arguments_of(^^Hold<^^int>)[0];
}

struct Box { info value; };
Box box{template_arguments_of(^^Hold<^^int>)[0]};
constinit info checked = template_arguments_of(^^Hold<^^int>)[0];
thread_local info thread = template_arguments_of(^^Hold<^^int>)[0];
