// [class.compare.secondary]/2: a defaulted `<` calls the template `<=>` of the
// global namespace, the only one there is (WP-5610).
//@ expect: run
//@ std: c++23
//@ exit: 7
//@ strict-diags
#include <compare>
template<class T> constexpr std::strong_ordering operator<=>(const T&, const T&) { return std::strong_ordering::equal; }
struct L { int e; bool operator<(const L&) const = default; };
int main() { return L{} < L{} ? 50 : 7; }
