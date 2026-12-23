#include <compare>
struct L { int v; bool operator==(const L&) const = delete; };
bool use(const L& a, const L& b) { return !(a == b); }
int main() {}
