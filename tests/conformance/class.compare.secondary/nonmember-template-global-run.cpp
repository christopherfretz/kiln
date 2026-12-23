// [class.compare.secondary]/2: a defaulted `!=` calls the template `==` of the
// global namespace, the only one there is (WP-5610).
//@ expect: run
//@ std: c++20
//@ exit: 7
//@ strict-diags
template<class T> constexpr bool operator==(const T&, const T&) { return true; }
struct L { int e; bool operator!=(const L&) const = default; };
int main() { return L{} != L{} ? 50 : 7; }
