// [temp.expl.spec]/5, [module.interface] (WP-4138):
// Out-of-line nested class `OutN` of an instantiated class-scope explicit
// specialization defined in a named module interface emits strong static data
// member, member functions, key function, vtable, and RTTI, while an importing
// TU references them externally and executes cleanly.
//@ expect: run
//@ std: c++20
//@ module: csom=Inputs/class-scope-outn-mod.cppm
//@ stdout: 24 1
import csom;

extern "C" int printf(const char *, ...);

struct DerivedOutN : O<char>::I<int>::OutN {
  int ov() override { return 99; }
};

int main() {
  O<char>::I<int>::OutN x;
  O<char>::I<int>::OutN *p = &x;
  DerivedOutN d;
  O<char>::I<int>::OutN *bd = &d;
  int r = O<char>::I<int>::OutN::on + x.og() + p->ov();
  int rtti_ok = dynamic_cast<DerivedOutN *>(bd) == &d && dynamic_cast<DerivedOutN *>(p) == nullptr;
  printf("%d %d\n", r, rtti_ok);
  return (r == 24 && rtti_ok == 1) ? 0 : 1;
}
