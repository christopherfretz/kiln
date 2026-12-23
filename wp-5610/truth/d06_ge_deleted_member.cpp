#include <compare>
struct L { int v; std::strong_ordering operator<=>(const L&) const = delete; };
bool use(const L& a, const L& b) { return (a <=> b) >= 0; }
int main() {}
