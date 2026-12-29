#pragma once
#include <cstddef>
namespace app {
template<class T> constexpr std::size_t twice(T) { return 2 * sizeof(T); }
}
