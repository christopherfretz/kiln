struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f() { int r = 0; template for (int b = 1; constexpr int v : gr) { template for (constexpr int w : qr) { if (w == 2) break; if (v == 3) continue; r += v * w + b; } } return r; }
int u = f<int>();
