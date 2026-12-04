export module wp4097_generic_lambda_local_class;

export inline auto mod_basic = [](auto t) {
  struct L {
    int m() { return sizeof(decltype(t)); }
  };
  return L{}.m();
};

export inline auto mod_on_demand = [](auto t) {
  struct L {
    static constexpr int k() { return sizeof(decltype(t)); }
    int n = k();
    int a() { return b(); }
    constexpr int b() { return sizeof(decltype(t)); }
    int d(int x = k()) { return n + x + a(); }
  };
  return L{}.d();
};

export template <class U>
struct ModStruct {
  static constexpr auto g = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(U) + sizeof(decltype(t)); }
    };
    return L{}.a();
  };
};
