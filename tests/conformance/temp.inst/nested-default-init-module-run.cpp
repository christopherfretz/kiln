// [temp.inst]/11, [basic.start.dynamic] (WP-5852): a variable that a
// default initializer of a module's interface names through another one
// starts once, whether the importers use nothing of it, the inner
// initializer or the outer one.
//@ expect: run
//@ std: c++20
//@ module: nested_default_init=Inputs/nested-default-init.cppm
//@ unit: Inputs/nested-default-init-user.cpp
//@ strict-diags
import nested_default_init;
extern "C" int printf(const char *, ...);
int user();
struct Again { int a = gd(Id<2>()); };
int again() {
  G<Id<1>> a{};
  E e = Id<4>();
  S5 s{};
  return *a.f.p + Again().a + *s.a.g.f.p + S10<int>().a;
}
int main() {
  int bad = 0;
  for (int i = 1; i <= 11; ++i)
    if (count[i] != 1) {
      printf("%d started %d times\n", i, count[i]);
      bad = 1;
    }
  return bad || again() != 4 || user() != 8;
}
