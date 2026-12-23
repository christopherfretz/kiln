#include <compare>
struct L { int v; std::strong_ordering operator<=>(const L&) const; friend std::strong_ordering operator<=>(const L&, const L&); };
bool use(const L& a, const L& b) { return (a <=> b) >= 0; }
int main() {}
