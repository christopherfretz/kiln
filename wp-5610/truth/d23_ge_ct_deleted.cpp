#include <compare>
template <class T> struct S { T v; std::strong_ordering operator<=>(const S&) const = delete; }; using L = S<int>;
bool use(const L& a, const L& b) { return (a <=> b) >= 0; }
int main() {}
