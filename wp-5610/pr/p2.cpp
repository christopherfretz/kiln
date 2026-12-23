struct L { int v; constexpr bool operator==(const L& o) const { return v == o.v; }
  friend constexpr bool operator!=(const L&, const L&) = default; };
template <class T> constexpr int pick() { if constexpr (requires(const T& a) { a != a; }) return 7; else return 50; }
int main() { return pick<L>(); }
