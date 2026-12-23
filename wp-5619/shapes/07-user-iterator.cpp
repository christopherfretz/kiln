// class iterator: not a pointer, so N is not counted by end - begin (ADL begin/end)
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
template <class T> int f() { int r = 0; template for (constexpr int v : qr) { r += v; } return r; }
int u = f<int>();
