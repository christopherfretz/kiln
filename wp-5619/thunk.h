#pragma once
#include <cstddef>
#include <ranges>
#include "kiln_meta.h"
consteval std::size_t n1() { auto r = std::meta::__kiln_reflect_constant_array(std::views::iota(0, 3) | std::views::transform([](int i) { return i * 3; })); return extract<const int *>(r)[2]; }
inline constexpr std::size_t a1 = n1();
static_assert(n1() == 6);
