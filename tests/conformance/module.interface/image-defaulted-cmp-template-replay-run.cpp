// [class.compare.default]/1, [module.interface], spec/modules.md §11.11
// (WP-5557): as image-defaulted-cmp-template-run.cpp for the lookups a
// module image does not carry (through a using-declaration or a block-scope
// function declaration): those declarations are replayed.
//@ expect: run
//@ std: c++20
//@ module: imgdcr=Inputs/img-defaulted-cmp-tpl-replay.cppm
import imgdcr;
template <class X> bool ok() { return X{{1}} == X{{2}} && !(X{{1}} == X{{1}}); }
int main() {
  if (!ok<q::U<E>>()) return 9;
  if (!block_using(E{1}, E{2}) || block_using(E{1}, E{1})) return 10;
  if (!block_decl(e::F{1}, e::F{2}) || block_decl(e::F{1}, e::F{1})) return 11;
}
