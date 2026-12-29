#pragma once
namespace app {
template<class T> constexpr unsigned long twice(T) { return 2 * sizeof(T); }
}
