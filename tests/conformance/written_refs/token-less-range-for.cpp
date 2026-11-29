// Token-less selections for range-based for (spec/ast.md §18.15, WP-3706):
// member begin/end, ADL begin/end with associated set, array built-in
// begin/end, iterator operators (!=, ++, *) member/ADL/udir, dependent
// template per-specialization rows, and non-dependent inside template once.
//@ std: c++20
//@ written-refs: token-less-range-for.refs
namespace n {
struct It {
  int *p;
  bool operator!=(const It &o) const { return p != o.p; }
  It &operator++() { ++p; return *this; }
  int operator*() const { return *p; }
};
struct V {
  int a[2];
  It begin() { return {a}; }
  It end() { return {a + 2}; }
};
struct AdlIt {
  int *p;
};
bool operator!=(AdlIt a, AdlIt b) { return a.p != b.p; }
AdlIt &operator++(AdlIt &a) { ++a.p; return a; }
int operator*(AdlIt a) { return *a.p; }
struct W {
  int a[2];
};
AdlIt begin(W &w) { return {w.a}; }
AdlIt end(W &w) { return {w.a + 2}; }
} // namespace n

namespace udir_ns {
struct UIt {
  int *p;
};
bool operator!=(UIt a, UIt b) { return a.p != b.p; }
UIt &operator++(UIt &a) { ++a.p; return a; }
int operator*(UIt a) { return *a.p; }
} // namespace udir_ns

struct URange {
  int a[2];
  udir_ns::UIt begin() { return {a}; }
  udir_ns::UIt end() { return {a + 2}; }
};

void non_dep(n::V &v, n::W &w, URange &u) {
  int sum = 0;
  for (auto x : v) sum += x;
  for (auto x : w) sum += x;
  int arr[2] = {1, 2};
  for (auto x : arr) sum += x;
  {
    using namespace udir_ns;
    for (auto x : u) sum += x;
  }
}

n::V global_v;
template <class R> int dep_loop(R &r) {
  int sum = 0;
  for (auto x : global_v) sum += x;
  for (auto x : r) sum += x;
  return sum;
}

void use_dep(n::V &v, n::W &w) {
  int arr[2] = {1, 2};
  dep_loop(v);
  dep_loop(w);
  dep_loop(arr);
}
