// [temp.inst]/12, [dcl.fct.default]/4, [module.reach]/2 (WP-5040): the
// default arguments of the members of class specializations a module
// interface instantiates (G<int> and its nested N, D<int> and its base
// B<int>, C<int> through its deduction guide) are instantiated at the
// importer's calls: a static and a non-static member, a constructor, an
// operator, a member template, an out-of-line definition, a nested
// class's member, a base's member and a deduced class's constructor.
//@ expect: run
//@ std: c++20
//@ module: smdr=Inputs/spec-member-defaults.cppm
import smdr;
int main() {
  G<int> a;
  C c1(2);
  int got = G<int>::g() + G<int>::o() + a.v + a() + G<int>::h(1) + G<int>::d() +
            G<int>::N::n() + D<int>::b() + c1.v + module_use();
  return got == 3 + 1 + 4 + 5 + 5 + 7 + 11 + 13 + 19 + (4 + 3) ? 0 : 1;
}
