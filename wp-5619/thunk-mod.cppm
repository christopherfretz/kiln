module;
#include <cstddef>
#include <ranges>
#include "kiln_meta.h"
export module M;
export consteval std::size_t n1() { auto r = std::meta::__kiln_reflect_constant_array(std::views::iota(0, 3) | std::views::transform([](int i) { return i * 3; })); return extract<const int *>(r)[2]; }
export inline constexpr std::size_t a1 = n1();
