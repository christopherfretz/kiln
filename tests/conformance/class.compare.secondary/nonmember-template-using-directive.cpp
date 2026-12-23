// [class.compare.secondary]/2: a defaulted member `!=` whose only usable `==` is a
// template a using-directive makes visible is not deleted (WP-5610). The
// class's own `!=` is a candidate only for the written `a != b`.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
namespace n { template<class T> constexpr bool operator==(const T&, const T&) { return true; } }
using namespace n;
struct L { bool operator!=(const L&) const = default; };
bool b = L{} != L{};
