// inst-template-template-arg-module-image.cpp's unit replayed by the
// importer (spec/ast.md §18.9.4): the importer records the unit's names
// and rows by parsing it; the same golden (the two files keep their code
// on the same lines).
//
//
//
//
//@ module: ttarg_mod=Inputs/ttarg_mod.cppm
//@ written-refs: inst-template-template-arg-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
//
import ttarg_mod;
int run() { return sizeof(tg::W<tg::B>) + sizeof(tg::TT<int>::I<tg::B>) + tg::in_unit() +
                    sizeof(tg::TA<tg::B>) + tg::CC<tg::B> + tg::lf<tg::B>(); }
