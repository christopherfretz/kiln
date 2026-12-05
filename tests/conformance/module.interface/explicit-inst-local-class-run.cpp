// [temp.explicit]/10, [class.local], [module.interface] (WP-4439, WP-4440):
// an explicit instantiation definition of an exported function template (or
// class template member function) in a module interface does not explicitly
// instantiate local classes or their member functions; the importer emits
// their definitions and vtables on use (`linkonce_odr`) so the module and
// importer link cleanly across BMI kind-1, kind-2 replay, and kind-2 image.
// Also exercises `template auto rec_used_first<int>();` after prior use in
// the module interface (WP-4440).
//@ expect: run
//@ std: c++23
//@ module: xilc=Inputs/explicit-inst-local-class.cppm
import xilc;

template <class T> struct Unptr;
template <class T> struct Unptr<T *> {
  using type = T;
};

int main() {
  auto x = rec<int>();
  auto y = x.make_m();
  auto d = x.make_dyn();
  auto uf = rec_used_first<int>();
  using P = typename Unptr<decltype(rec_ptr<int>())>::type;
  P p_direct;
  struct Sub : P {
    int pv() override { return 14; }
  };
  Sub sub;
  P &pref = sub;
  S<int> s;
  auto z = s.f();
  auto lam = rec_lam<int>();
  return (x.g() == 4 && x.s() == 5 && x.v() == 6 && y.h() == 7 && d.dv() == 11 &&
          uf.g() == 12 && use_in_mod() == 12 && p_direct.pv() == 13 &&
          pref.pv() == 14 && z.g2() == 8 && lam() == 9)
             ? 0
             : 1;
}
