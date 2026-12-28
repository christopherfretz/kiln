// [meta.reflection.names]/8, [cpp.replace.general], spec/ast.md §5.8
// "Position" (WP-5556): source_location_of a declaration written in a
// macro invocation is where the outermost invocation STARTS, as GCC 16.1
// gives it.
//@ expect: run
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ stdout: v0 28:5
//@ stdout: v1 29:1
//@ stdout: v1b 29:1
//@ stdout: v2 33:1
//@ stdout: S 36:1
//@ stdout: S::m 36:1
//@ stdout: S::m2 36:1
//@ stdout: v5 40:1
//@ stdout: N::v3 44:1
//@ stdout: e2 48:1
//@ stdout: v4 55:3
//@ stdout: f.p 51:8
//@ stdout: f.q 51:8
//@ stdout: v0 used in a macro 28:5
#include <meta>
#include <cstdio>
#define ID(...) __VA_ARGS__
#define VARD(n) int n;
#define NEST(...) ID(__VA_ARGS__)
int v0;
ID(
   int v1;
   int v1b;
)
VARD(
   v2
)
ID(
  struct S { int m;
     int m2; };
)
ID( ID(
  int v5;
  )
)
NEST(
  namespace N {
    int v3; }
)
ID( enum E {
    e1, e2 };
)
void f(ID( int p,
   int q
   )) ;
#define OBJ int v4;
  OBJ
template <std::meta::info R> void show(const char *n) {
  constexpr auto l = std::meta::source_location_of(R);
  std::printf("%s %u:%u\n", n, (unsigned)l.line(), (unsigned)l.column());
}
template <std::meta::info F, int I> consteval std::meta::info parm() { return std::meta::parameters_of(F)[I]; }
int main() {
  show<^^v0>("v0"); show<^^v1>("v1"); show<^^v1b>("v1b"); show<^^v2>("v2"); show<^^S>("S"); show<^^S::m>("S::m"); show<^^S::m2>("S::m2");
  show<^^v5>("v5"); show<^^N::v3>("N::v3"); show<^^e2>("e2"); show<^^v4>("v4");
  show<parm<^^f, 0>()>("f.p"); show<parm<^^f, 1>()>("f.q");
  show<ID(
     ^^v0
     )>("v0 used in a macro");
}
