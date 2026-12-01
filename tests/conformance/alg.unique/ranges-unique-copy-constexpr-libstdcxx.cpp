// [alg.unique] (std::ranges::unique_copy is constexpr), [expr.const]:
// libstdc++'s forward-output path returns `{__first, std::move(++__result)}`,
// a std::move of an incremented local iterator. kiln rejected the constant
// evaluation ("the address of a register value was taken"; WP-3845).
// Host-native libstdc++, no pinned target.
//@ args: -stdlib=libstdc++
//@ std: c++26
//@ strict-diags
#include <algorithm>
#include <array>
#include <iterator>

constexpr bool contiguous() {
  std::array<int, 7> in{1, 1, 2, 3, 3, 3, 4};
  std::array<int, 7> out{};
  auto r = std::ranges::unique_copy(in, out.begin());
  return r.in == in.end() && r.out == out.begin() + 4 && out[0] == 1 && out[1] == 2 &&
         out[2] == 3 && out[3] == 4;
}
static_assert(contiguous());

constexpr bool with_predicate() {
  int in[6] = {1, 3, 2, 4, 7, 5};
  int out[6] = {};
  auto same_parity = [](int a, int b) { return (a - b) % 2 == 0; };
  auto r = std::ranges::unique_copy(in, in + 6, out, same_parity);
  return r.out - out == 3 && out[0] == 1 && out[1] == 2 && out[2] == 7;
}
static_assert(with_predicate());

constexpr bool output_iterator_only() {
  int in[4] = {5, 5, 6, 6};
  int out[4] = {};
  auto r = std::ranges::unique_copy(in, std::counted_iterator(out, 4));
  return r.out.count() == 2 && out[0] == 5 && out[1] == 6;
}
static_assert(output_iterator_only());
int main() {}
