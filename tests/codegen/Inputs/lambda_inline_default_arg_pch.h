#pragma once

template<class T> constexpr int pch_default(T x, int y = [] { return 8; }()) {
  return x + y;
}

inline int before_pch() { return pch_default(1); }
