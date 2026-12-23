// [class.compare.secondary]/2: the body of a defaulted `!=` or `<` calls the
// template `==` or `<=>` that a using-directive or the global namespace makes
// visible, the only candidate (WP-5610). On AArch64.
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
#include "../cmp.categories/Inputs/compare.h"
namespace n { template <class T> bool operator==(const T&, const T&) { return true; } }
int local() {
  using namespace n;
  struct L { int e; bool operator!=(const L&) const = default; };
  return L{} != L{} ? 50 : 7;
}
namespace d {
using namespace n;
struct L { int e; bool operator!=(const L&) const = default; };
bool ne(const L& a, const L& b) { return a != b; }
}
template <class T> bool operator==(const T&, const T&) { return true; }
template <class T> std::strong_ordering operator<=>(const T&, const T&) { return std::strong_ordering::equal; }
struct N { int e; bool operator!=(const N&) const = default; };
struct O { int e; bool operator<(const O&) const = default; };
bool ne(const N& a, const N& b) { return a != b; }
bool lt(const O& a, const O& b) { return a < b; }
