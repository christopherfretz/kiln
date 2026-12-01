// Specialization targets written in a header (spec-target-header.cpp).
#pragma once
namespace legacy { template <class T> struct fp { static constexpr int v = 0; };
template <> struct fp<int> { static constexpr int v = 1; }; }
namespace hs {
template <class T> struct C { static constexpr int v = 0; };
template <class T> struct C<T*> { static constexpr int v = 1; };
template <> struct C<int> { static constexpr int v = 2; };
template struct C<long>;
extern template struct C<short>;
template <class T> int f(T) { return 0; }
template <> int f<int>(int) { return 1; }
template int f<long>(long);
extern template int f<short>(short);
template <class T> constexpr int v = 0;
template <> constexpr int v<int> = 1;
#define HS_IS_FLOW(T) \
  template <> struct C<T> { static constexpr int v = 3; };
HS_IS_FLOW(char)
}
