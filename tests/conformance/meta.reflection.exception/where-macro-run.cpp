// [meta.reflection.exception], [cpp.replace.general], spec/ast.md §5.8
// "Position" (WP-5556): where() of an exception that a reflection
// function called in a macro invocation throws is where the outermost
// invocation STARTS, as GCC 16.1 gives it.
//@ expect: run
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ stdout: e1 18:3
//@ stdout: e2 23:3
//@ stdout: e3 29:3
#include <meta>
#include <cstdio>
#define ID(...) __VA_ARGS__
#define BODY(x) (void)std::meta::type_of(x)
struct L { unsigned l, c; };
consteval L e1() { try {
  ID(
     (void)std::meta::type_of(^^int);
  )
 } catch (std::meta::exception &e) { return {e.where().line(), e.where().column()}; } return {}; }
consteval L e2() { try {
  ID( ID(
     (void)std::meta::type_of(^^int)
    )
  );
 } catch (std::meta::exception &e) { return {e.where().line(), e.where().column()}; } return {}; }
consteval L e3() { try {
  BODY(
     ^^int
  );
 } catch (std::meta::exception &e) { return {e.where().line(), e.where().column()}; } return {}; }
constexpr L r1 = e1(), r2 = e2(), r3 = e3();
int main() {
  std::printf("e1 %u:%u\ne2 %u:%u\ne3 %u:%u\n", r1.l, r1.c, r2.l, r2.c, r3.l, r3.c);
}
