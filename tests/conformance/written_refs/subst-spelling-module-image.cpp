// Spelling records carried by a module's declaration image (WP-5118,
// spec/ast.md §18.14.13): keys whose arguments hold a pack (`first_t`,
// one element a decltype as written), a decltype argument (`pair_t`) and a
// default, written in the unit, in its class template and in the importer,
// keep the records the unit made; subst-spelling-module-replay.cpp has the
// same golden.
//@ module: spelling_mod=Inputs/spelling_mod.cppm
//@ two-step
//@ written-refs: subst-spelling-module.refs
//@ args: -fkiln-dump-written-ref-spellings -fkiln-bmi-image
//@ std: c++20
import spelling_mod;
using U1 = id_t<long>;
using U2 = first_t<short, id_t<long>>;
using U3 = pair_t<char, decltype(declval<int>())>;
Use<int> u;
