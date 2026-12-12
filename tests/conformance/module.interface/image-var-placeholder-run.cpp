// [dcl.spec.auto.general]/11, [dcl.type.class.deduct]/1, [temp.inst]/7,
// [module.interface], spec/modules.md §11.11 (WP-5051): variable
// template specializations of placeholder type (`auto`, `decltype(auto)`,
// a constrained `auto`, `auto&`, a static data member template, a
// partial specialization's) and of a deduced class type, instantiated in
// the module, keep their initializers in the importer, in constant
// evaluation and at run time. Under `--bmi-image` the unit is not
// imaged (the importer would deduce their types from initializers it has
// not read yet) and the program behaves exactly as with the replayed
// source.
//@ expect: run
//@ std: c++20
//@ module: imgvp=Inputs/img-var-placeholder.cppm
//@ stdout: 5 6 7 8 3 5 8 14 4 19 | 5 6 9 5
import imgvp;
extern "C" int printf(const char *, ...);

static_assert(vp::c == sizeof(int) + 1 && vp::ck<int> == 5);
static_assert(vp::d == 7 && vp::dk<int> == 7 && vp::s == 8 && vp::sk<int> == 8);
static_assert(vp::w.v == 5 && vp::wk<int>.v == 5 && vp::m == 8 && vp::S::m<int> == 8);
static_assert(vp::p == 14 && vp::pk<int *> == 14 && vp::pk<int> == 1 && vp::i == 4);

int main() {
  printf("%d %d %d %d %d %d %d %d %d %ld | ", (int)vp::c, (int)vp::r, (int)vp::d, (int)vp::s,
         vp::g, vp::w.v, (int)vp::m, (int)vp::p, vp::i, vp::body());
  printf("%d %d %d %d\n", (int)vp::ck<int>, (int)vp::rk<int>, (int)vp::ck<char[8]>,
         vp::wk<int>.v);
  return &vp::g == &vp::ref<int> && &vp::ref<char> == &vp::g0 ? 0 : 1;
}
