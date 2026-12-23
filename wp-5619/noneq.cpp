struct End {};
struct Plus { const int *p; constexpr const int &operator*() const { return *p; } };
struct It { const int *p; constexpr It &operator++() { ++p; return *this; } constexpr bool operator!=(End) const { return *p != 0; } constexpr long operator-(It o) const { return p - o.p; }
            constexpr Plus operator+(long n) const { return {p + n}; } constexpr const int &operator*() const { return *p; } };
struct R { int d[3]; constexpr It begin() const { return {d}; } constexpr It end_() const { return {d + 2}; } constexpr End end() const { return {}; } };
constexpr R gr{{3, 4, 0}};
int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }   // begin + i is a Plus, with no operator!=
int g() { int r = 0; template for (int v : gr) { r += v; } return r; }
int main() { return f() == 7 && g() == 7 ? 0 : 1; }
