// [stmt.if], [temp.inst] (WP-5852). The inner lambda's default belongs to
// its own call operator. Holding its uses along with the outer generic
// lambda's default would lose the start of v<1> at level 22.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
int start(int i) { printf("%d ", i); return i; }
template <int N> int v = start(N);
int main() {
  auto l = [](auto, int i = [](int j = v<1>) { return 0; }(1)) { return i; };
  if constexpr (false) { (void)l(0); }
  (void)l(0);
}
