#pragma once
#include <cstddef>
namespace old {
template<class T> constexpr std::size_t twice(T) { return 2 * sizeof(T); }
}
