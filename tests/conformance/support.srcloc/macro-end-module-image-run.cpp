// [support.srcloc.cons], [module.interface], spec/ast.md §5.8 "Position" (WP-5556): macro-end-module-run.cpp
// from the module's declaration image, which computes the values again.
//@ expect: run
//@ std: c++20
//@ module: macro_end=Inputs/macro-end-module.cppm
//@ args: -fkiln-bmi-image
//@ oracle: none
//@ skip(clang): a kiln flag; macro-end-module-run.cpp runs clang
//@ stdout: u1 25:42:macro-end-module-image-run.cpp
//@ stdout: u1r 25:84:macro-end-module-image-run.cpp
//@ stdout: u3 25:120:macro-end-module-image-run.cpp
//@ stdout: u3r 25:166:macro-end-module-image-run.cpp
//@ stdout: up 25:194:macro-end-module-image-run.cpp
//@ stdout: h1 7:44:macro-end-module.cppm
//@ stdout: h4 8:54:macro-end-module.cppm
//@ stdout: h6 26:52:macro-end-module-image-run.cpp
//@ stdout: h6i 26:83:macro-end-module-image-run.cpp
//@ stdout: h7 11:44:macro-end-module.cppm
//@ stdout: 15039 60 340
#include <cstdio>
#include <cstring>
import macro_end;
#define ID(...) __VA_ARGS__
static void show(const char *n, P p) { const char *b = std::strrchr(p.f, '/'); std::printf("%s %u:%u:%s\n", n, p.l, p.c, b ? b + 1 : p.f); }
int main() { constexpr P u1 = ID( pos()  ); show("u1", u1); show("u1r", ID( pos()  )); constexpr P u3 = ID( ag(Agg{})  ); show("u3", u3); show("u3r", ID( ag(Agg{})  )); show("up", ID( Agg{}.p  ));
 show("h1", h1); show("h4", h4<int>()); show("h6", h6(1)); show("h6i", ID( h6(1)  )); show("h7", h7()); std::printf("%d %d %d\n", h9(), h10, (int)sizeof(Alias)); }
