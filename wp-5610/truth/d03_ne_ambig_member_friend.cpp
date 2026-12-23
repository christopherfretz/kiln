#include <compare>
struct L { int v; bool operator==(const L&) const; friend bool operator==(const L&, const L&); };
bool use(const L& a, const L& b) { return !(a == b); }
int main() {}
