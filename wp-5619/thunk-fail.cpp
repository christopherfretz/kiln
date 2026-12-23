#include <cstddef>
#include <ranges>
#include "kiln_meta.h"
using namespace std::meta;
struct NC { int v; int operator()(int i) const { return v + i; } };            // not constexpr
consteval std::size_t f1() { auto r = __kiln_reflect_constant_array(std::views::iota(0, 3) | std::views::transform(NC{1})); return 1; }
static_assert(f1() == 1);
consteval std::size_t f2() { int a[2] = {1, 2}; auto r = __kiln_reflect_constant_array(std::views::iota(0, 3) | std::views::transform([&](int i) { return a[i]; })); return 1; }
static_assert(f2() == 1);                                                      // a[2]
consteval std::size_t f3() { auto r = __kiln_reflect_constant_array(std::views::iota(0, 3) | std::views::transform([](int i) { return i == 2 ? throw 1 : i; })); return 1; }
static_assert(f3() == 1);
struct U { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 3; } };
consteval std::size_t f4() { U u{{1, 2}}; auto r = __kiln_reflect_constant_array(u); return 1; }
static_assert(f4() == 1);                                                      // reads past the end
static_assert(f4() == 1);                                                      // and again: the same thunk
