// [meta.reflection.exception], [support.srcloc.cons], spec/ast.md §5.8
// "Position" (WP-5556): where() of an exception the program constructs
// itself is the constructor's default argument, source_location::current(),
// so in a macro invocation it is the invocation's LAST token, as for a
// class of the program's own with the same constructor (each row prints
// both). GCC 16.1 gives the invocation's start, in its columns
// (docs/status/deviations.md). The where() of an exception a reflection
// function throws is the start in both: where-macro-run.cpp.
// This is kiln at clang 19's level; where-macro-constructed-run.cpp runs at the oracle's.
//@ expect: run
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain} -fclang-compat=19
//@ skip(clang): clang does not implement P2996 reflection
//@ stdout: w1 33:3 38:3
//@ stdout: w2 45:4 51:4
//@ stdout: w3 56:11 60:11
//@ stdout: w4 63:81 64:82
#include <meta>
#include <cstdio>
#define ID(...) __VA_ARGS__
#define THROW(T, x) throw T(x, ^^int)
struct L { unsigned l, c; };
struct Own {
  std::source_location w;
  consteval Own(std::u8string_view, std::meta::info,
                std::source_location w = std::source_location::current()) : w(w) {}
  consteval std::source_location where() const { return w; }
};
template <class T> consteval L pos(const T &e) { return {e.where().line(), e.where().column()}; }
// One invocation over three lines.
consteval L f1() { try {
  ID(
     throw std::meta::exception(u8"x", ^^int);
  )
 } catch (std::meta::exception &e) { return pos(e); } return {}; }
consteval L g1() { try {
  ID(
     throw Own(u8"x", ^^int);
  )
 } catch (Own &e) { return pos(e); } return {}; }
// Nested invocations: the outermost decides.
consteval L f2() { try {
  ID( ID(
     throw std::meta::exception(u8"x", ^^int)
    )
   );
 } catch (std::meta::exception &e) { return pos(e); } return {}; }
consteval L g2() { try {
  ID( ID(
     throw Own(u8"x", ^^int)
    )
   );
 } catch (Own &e) { return pos(e); } return {}; }
// Constructed in the macro's body.
consteval L f3() { try {
  THROW(std::meta::exception,
     u8"x");
 } catch (std::meta::exception &e) { return pos(e); } return {}; }
consteval L g3() { try {
  THROW(Own,
     u8"x");
 } catch (Own &e) { return pos(e); } return {}; }
// Not thrown, only constructed.
consteval L f4() { std::meta::exception e = ID(std::meta::exception("x", ^^int) ); return pos(e); }
consteval L g4() { Own                  e = ID(Own                 (u8"x", ^^int)); return pos(e); }
constexpr L r[] = {f1(), g1(), f2(), g2(), f3(), g3(), f4(), g4()};
int main() {
  for (int i = 0; i < 8; i += 2)
    std::printf("w%d %u:%u %u:%u\n", i / 2 + 1, r[i].l, r[i].c, r[i + 1].l, r[i + 1].c);
}
