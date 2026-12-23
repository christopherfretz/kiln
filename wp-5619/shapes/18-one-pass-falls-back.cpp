// begin + i has another type (It2) whose != takes only an rvalue: the one-pass count fails on the named __iter, the separate count works
struct It2 { const int *p; constexpr int operator*() const { return *p; } };
struct It {
  const int *p;
  constexpr It &operator++() { ++p; return *this; }
  constexpr It2 operator+(long n) const { return {p + n}; }
  constexpr long operator-(It o) const { return p - o.p; }
  constexpr bool operator!=(It o) const { return p != o.p; }
};
constexpr bool operator!=(It2 &&a, It b) { return a.p != b.p; }
struct R { int d[2]; constexpr It begin() const { return {d}; } constexpr It end() const { return {d + 2}; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u = f<int>();
