// [class.compare.default]/1, [temp.dep.candidate]: a header's class
// templates and local classes compare their members with the operators
// unqualified lookup found at the `= default` in the header, wherever they
// are instantiated. With `--pch-diff`, the header's snapshot carries those
// lookups (WP-5557).
//@ expect: run
//@ std: c++20
#include "Inputs/defaulted_cmp_template.h"
bool operator==(const e::F& a, const e::F& b) { return a.v + 1 == b.v; }
// `n::operator==` compares `a.v + 1` with `b.v`; the global template says
// that everything is equal.
template <class X> bool ok() { return X{{1}} == X{{2}} && !(X{{1}} == X{{1}}); }
static_assert(n::L<E>{{1}} == n::L<E>{{2}} && !(n::L<E>{{1}} == n::L<E>{{1}}));
static_assert(local(E{1}, E{2}) && !local(E{1}, E{1}));
static_assert(!C<A<e::E>>);
int main() {
  if (!ok<n::L<E>>()) return 1;
  if (!ok<n::F<E>>()) return 2;
  if (!(n::S<E>::M<int>{{1}, 1} == n::S<E>::M<int>{{2}, 1}) || n::S<E>::M<int>{{1}, 1} == n::S<E>::M<int>{{1}, 1})
    return 3;
  if (!ok<n::I<E>>() || !(n::i == n::I<E>{{2}})) return 4;
  if (!ok<n::J<E>>() || !n::j()) return 5;
  if (!ok<p::D<E>>()) return 6;
  if (!local(E{1}, E{2}) || local(E{1}, E{1})) return 7;
  if (!lambda(E{1}, E{2}) || lambda(E{1}, E{1})) return 8;
  if (!ok<q::U<E>>()) return 9;
  if (!block_using(E{1}, E{2}) || block_using(E{1}, E{1})) return 10;
  if (!block_decl(e::F{1}, e::F{2}) || block_decl(e::F{1}, e::F{1})) return 11;
}
