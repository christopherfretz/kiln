// Dependent template names as template template arguments (spec/ast.md
// §18.9.4, §18.10.2, WP-3919): their pattern nodes and written locations
// are carried in the unit's declaration image (the rebuilt name of
// `TT<int>`'s member template head too, and the defaults in the heads
// of the alias template `TA`, the concept `CC` and `lf`'s generic
// lambda), so the importer's specializations for `tg::B` get their rows; the dump is the one a
// replay of the unit gives (inst-template-template-arg-module-replay.cpp
// has the same golden).
//@ module: ttarg_mod=Inputs/ttarg_mod.cppm
//@ two-step
//@ written-refs: inst-template-template-arg-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import ttarg_mod;
int run() { return sizeof(tg::W<tg::B>) + sizeof(tg::TT<int>::I<tg::B>) + tg::in_unit() +
                    sizeof(tg::TA<tg::B>) + tg::CC<tg::B> + tg::lf<tg::B>(); }
