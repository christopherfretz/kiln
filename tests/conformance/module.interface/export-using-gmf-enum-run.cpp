// [module.reach]/5, [module.interface]/7 (WP-4300): enumerations declared in
// a module's global module fragment and re-exported with `export using`
// expose their enumerators to qualified lookup (`En::ea`, `Sc::sa`, `E::ta`,
// `U::ua`, `En2Td::eb`, `En2Alias::eb`, `MEn::ma`, `IEn::ia`, `Fwd::fa`),
// and unscoped enumerators are also visible in the same namespace where the
// enumeration itself is re-exported (`ea`, `::ea`, `N::na`, `ia`, `fa`).
//@ expect: run
//@ std: c++20
//@ module: egmfenum=Inputs/export-using-gmf-enum.cppm
import egmfenum;

static_assert(En::ea == 4);
static_assert(ea == 4);
static_assert(::ea == 4);
static_assert(fe(En::ea) == 4);
static_assert(fe(ea) == 4);
static_assert(fsc(Sc::sa) == 7);
static_assert(E::ta == 11);
static_assert(fte(E::ta) == 11);
static_assert(U::ua == 13);
static_assert(En2Td::eb == 17);
static_assert(En2Alias::eb == 17);
static_assert(N::NEn::na == 19);
static_assert(N::na == 19);
static_assert(MEn::ma == 23);
static_assert(IEn::ia == 29);
static_assert(ia == 29);
static_assert(Fwd::fa == 31);
static_assert(fa == 31);

int via_using_ns() {
  using namespace N;
  return na;
}

int main() {
  enum En x = ea;
  int total = fe(En::ea) + fe(x) + fsc(Sc::sa) + fte(E::ta) + U::ua + En2Td::eb + En2Alias::eb +
              N::NEn::na + N::na + via_using_ns() + MEn::ma + IEn::ia + ia + Fwd::fa + fa +
              module_fe(En::ea);
  return total == 278 ? 0 : 1;
}
