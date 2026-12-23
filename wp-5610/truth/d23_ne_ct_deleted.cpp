#include <compare>
template <class T> struct S { T v; bool operator==(const S&) const = delete; }; using L = S<int>;
bool use(const L& a, const L& b) { return !(a == b); }
int main() {}
