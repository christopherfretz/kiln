// [temp.expl.spec]/5, [module.interface] (WP-4056):
// When a named module interface defines the out-of-class key function,
// non-virtual member function, and static data member of an instantiated
// class-scope explicit specialization (`O<int>::I<int>`), the interface unit
// emits them and the vtable/RTTI strongly while multiple importing TUs
// reference them externally and link cleanly at -O2.
//@ expect: run
//@ std: c++20
//@ args: -O2
//@ module: cskfm=Inputs/class-scope-key-fn-mod.cppm
//@ unit: Inputs/class-scope-key-fn-mod-user.cpp
//@ stdout: 62 62
import cskfm;

extern "C" int printf(const char *, ...);
int cskfm_other();

int main() {
  O<int>::I<int> a;
  O<int>::I<int> *p = &a;
  int r1 = p->kf() + p->inl() + a.nf() + a.sd;
  int r2 = cskfm_other();
  printf("%d %d\n", r1, r2);
  return (r1 == 62 && r2 == 62) ? 0 : 1;
}
