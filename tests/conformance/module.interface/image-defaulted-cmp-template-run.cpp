// [class.compare.default]/1, [temp.dep.candidate], [module.interface],
// spec/modules.md §11.11 (WP-5557): an imported module's class templates
// and local classes compare their members with the operators unqualified
// lookup found at the `= default` in the module, also in a specialization
// the module itself made: the global template was selected without a
// diagnostic. Values an importer needs while it still reads a module image
// are in crates/kiln_driver/tests/image_defaulted_cmp.rs.
//@ expect: run
//@ std: c++20
//@ module: imgdct=Inputs/img-defaulted-cmp-tpl.cppm
import imgdct;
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
}
