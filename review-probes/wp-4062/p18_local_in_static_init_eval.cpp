struct O {
  static constexpr int v = [] {
    struct L { constexpr int g() const { return 7; } };
    return L{}.g();
  }();
  static_assert(v == 7);
};
