// The value differs per instantiation, not only when it is set; g++ agrees too. One answer for both would be wrong (WP-5712).
constexpr int f(int);
template <class T> auto t() { static const int &v = f(0); return v; }
int early() { return t<int>(); }
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template auto t<long>();
int main() { return early() == 55 && t<long>() == 30 ? 0 : 1; }
