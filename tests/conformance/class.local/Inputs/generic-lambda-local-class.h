#pragma once

inline auto pch_basic = [](auto t) {
  struct L {
    int m() { return sizeof(decltype(t)); }
  };
  return L{}.m();
};

inline auto pch_on_demand = [](auto t) {
  struct L {
    static constexpr int k() { return sizeof(decltype(t)); }
    int n = k();
    int a() { return b(); }
    constexpr int b() { return sizeof(decltype(t)); }
    int d(int x = k()) { return n + x + a(); }
  };
  return L{}.d();
};

template <class U>
struct PchStruct {
  static constexpr auto g = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(U) + sizeof(decltype(t)); }
    };
    return L{}.a();
  };
};
