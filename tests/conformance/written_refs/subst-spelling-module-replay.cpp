// subst-spelling-module-image.cpp's unit replayed by the importer (WP-5118,
// spec/ast.md §18.14.13): parsing the unit records the same spellings; the
// same golden (the two files keep their code on the same lines).
//
//
//@ module: spelling_mod=Inputs/spelling_mod.cppm
//@ written-refs: subst-spelling-module.refs
//@ args: -fkiln-dump-written-ref-spellings
//@ std: c++20
//
//
//
//
import spelling_mod;
using U1 = id_t<long>;
using U2 = first_t<short, id_t<long>>;
using U3 = pair_t<char, decltype(declval<int>())>;
Use<int> u;
static_assert(MappedN<Z> && MappedD<Z>);
