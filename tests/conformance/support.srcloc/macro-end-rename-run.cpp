// [support.srcloc.cons], spec/ast.md §5.8 "Position" (WP-5556): an array bound
// that holds a column inside a macro invocation changes when a name inside
// the invocation gets longer, since the position is the invocation's `)`:
// each pair differs only in the length of a namespace's name (`four` /
// `fives`). By row: std::source_location::current() and __builtin_COLUMN()
// in an argument, __builtin_COLUMN() in the macro's body, and a default
// argument used in a template. Reduced from real code.
//@ expect: run
//@ std: c++20
//@ stdout: 73 74
//@ stdout: 51 52
//@ stdout: 36 37
//@ stdout: 55 56
#include <cstdio>
#include <source_location>
#define ID(c) c
#define BODY(c) (c + __builtin_COLUMN())
namespace four { constexpr int nd(int c) { return c; } }
namespace fives { constexpr int nd(int c) { return c; } }
namespace four { template <class T> constexpr int here(T, std::source_location l = std::source_location::current()) { return l.column(); } }
namespace fives { template <class T> constexpr int here(T, std::source_location l = std::source_location::current()) { return l.column(); } }
int p1_4() { int a[ID(four::nd(std::source_location::current().column()))]; return sizeof(a) / 4; }
int p1_5() { int a[ID(fives::nd(std::source_location::current().column()))]; return sizeof(a) / 4; }
int p2_4() { int a[ID(four::nd(__builtin_COLUMN()))]; return sizeof(a) / 4; }
int p2_5() { int a[ID(fives::nd(__builtin_COLUMN()))]; return sizeof(a) / 4; }
int p3_4() { int a[BODY(four::nd(0))]; return sizeof(a) / 4; }
int p3_5() { int a[BODY(fives::nd(0))]; return sizeof(a) / 4; }
template <class T> int f(T) { int a[ID(four::here(T()))]; return sizeof(a) / 4; }
template <class T> int g(T) { int a[ID(fives::here(T()))]; return sizeof(a) / 4; }
int main() {
  std::printf("%d %d\n", p1_4(), p1_5());
  std::printf("%d %d\n", p2_4(), p2_5());
  std::printf("%d %d\n", p3_4(), p3_5());
  std::printf("%d %d\n", f(1), g(1));
}
