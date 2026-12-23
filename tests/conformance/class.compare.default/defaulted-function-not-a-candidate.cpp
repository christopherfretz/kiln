// [class.compare.default]/1, [class.compare.secondary]/2: the comparison
// being defaulted is not a candidate of its own definition, and passing it
// over leaves the other candidates as they were (WP-5610). It is visited
// here after the operator the comparison needs: `L`'s after `M`'s.
//@ expect: run
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
namespace eq_after {
struct M { int v; };
struct L;
bool operator==(const M&, M);
bool operator==(const L&, const L&);
struct L { M m; friend bool operator==(const L&, const L&); };
bool operator==(const L&, const L&) = default;
}
namespace eq_before {
struct M { int v; };
struct L;
bool operator==(const L&, const L&);
bool operator==(const M&, M);
struct L { M m; friend bool operator==(const L&, const L&); };
bool operator==(const L&, const L&) = default;
}
namespace ss_after {
struct M { int v; };
struct L;
std::strong_ordering operator<=>(const M&, M);
std::strong_ordering operator<=>(const L&, const L&);
struct L { M m; friend std::strong_ordering operator<=>(const L&, const L&); };
std::strong_ordering operator<=>(const L&, const L&) = default;
}
namespace ss_before {
struct M { int v; };
struct L;
std::strong_ordering operator<=>(const L&, const L&);
std::strong_ordering operator<=>(const M&, M);
struct L { M m; friend std::strong_ordering operator<=>(const L&, const L&); };
std::strong_ordering operator<=>(const L&, const L&) = default;
}
// Everything that differs is equal, so that the operator called shows.
bool eq_after::operator==(const M& a, M b) { return a.v != b.v; }
bool eq_before::operator==(const M& a, M b) { return a.v != b.v; }
std::strong_ordering ss_after::operator<=>(const M& a, M b) { return b.v <=> a.v; }
std::strong_ordering ss_before::operator<=>(const M& a, M b) { return b.v <=> a.v; }
template <class L> bool eq() { L a{{1}}, b{{2}}; return a == b && !(a == a) && b != b; }
template <class L> bool less() { L a{{1}}, b{{2}}; return b < a && !(a < b) && a >= b; }
int main() {
  if (!eq<eq_after::L>()) return 1;
  if (!eq<eq_before::L>()) return 2;
  if (!less<ss_after::L>()) return 3;
  if (!less<ss_before::L>()) return 4;
}
