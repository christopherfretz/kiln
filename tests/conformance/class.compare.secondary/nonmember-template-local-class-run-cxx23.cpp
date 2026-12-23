// [class.compare.secondary]/2: a local class's defaulted `!=` calls the
// template `==` a using-directive in the function makes visible (WP-5610).
//@ expect: run
//@ std: c++23
//@ exit: 7
//@ strict-diags
namespace n { template<class T> constexpr bool operator==(const T&, const T&) { return true; } }
int main() { using namespace n; struct L { int e; bool operator!=(const L&) const = default; }; return L{} != L{} ? 50 : 7; }
