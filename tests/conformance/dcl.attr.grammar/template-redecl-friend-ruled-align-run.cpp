// `aligned(16)` on a declaration, `aligned(32)` on the definition, `packed` on a
// friend after it: the friend's attribute counts as in g++, the two others merge
// as in clang, so the layout is neither's (docs/status/deviations.md). It is the
// same whether or not another specialization was instantiated before the
// friend. sizeof, alignof, offset: g++ 13, 14 and 16.1: 16 16 1; clang 19 and
// 22: 32 32 2. spec/sema-templates.md "Attributes of a specialization"
// (WP-6197).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 drop `packed`
//@ skip(gcc): g++ takes the first `aligned`
//@ stdout: Plain<short> 32 32 1
//@ stdout: Used<short> 32 32 1
//@ stdout: Used<int> 32 32 4
extern "C" int printf(const char *, ...);
template <class T> struct __attribute__((aligned(16))) Plain;
template <class T> struct __attribute__((aligned(32))) Plain { char c; T i; };
template <class T> struct __attribute__((aligned(16))) Used;
template <class T> struct __attribute__((aligned(32))) Used { char c; T i; };
constexpr int before = sizeof(Used<int>);
struct F {
  template <class T> friend struct __attribute__((packed)) Plain;
  template <class T> friend struct __attribute__((packed)) Used;
};
#define SHOW(...)                                                              \
  printf("%s %d %d %d\n", #__VA_ARGS__, (int)sizeof(__VA_ARGS__),              \
         (int)alignof(__VA_ARGS__), (int)__builtin_offsetof(__VA_ARGS__, i))
int main() {
  SHOW(Plain<short>);
  SHOW(Used<short>);
  SHOW(Used<int>);
}
