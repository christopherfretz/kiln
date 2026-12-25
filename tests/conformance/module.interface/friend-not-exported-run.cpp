// [module.interface]/2, [basic.lookup.argdep]/4.2: a friend declaration
// inhabits its class and not a namespace scope, so one in an exported class
// exports nothing. An importer does not find the function by name (its own
// `g(...)` answers 9), and finds it by argument-dependent lookup when the
// class is associated with the argument, exported or not (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: fne:part=Inputs/friend-not-exported-part.cppm
//@ module: fne=Inputs/friend-not-exported.cppm
//@ skip(clang): clang 22 does not find a friend that was declared first without `export` in the global namespace, and finds some by name; clang 19 finds all by name
import fne;

int gmf(...) { return 9; }
int pg(...) { return 9; }
int lg(...) { return 9; }
namespace plain_first { int g(...) { return 9; } int h(...) { return 9; } }
namespace defined { int g(...) { return 9; } }
namespace friend_first { int g(...) { return 9; } int h(...) { return 9; } }
namespace two { int g(...) { return 9; } }
namespace tmpl { int g(...) { return 9; } int h(...) { return 9; } }
namespace inst { int g(...) { return 9; } int flag(...) { return 9; } }
namespace reach { int g(...) { return 9; } }

template <class T> int dependent(T t) { return g(t); }

int main() {
  plain_first::E pe; defined::E de; friend_first::E fe; two::E we; tmpl::E te;
  auto re = reach::make();
  int by_name[] = {
      (gmf)(GE{}), (pg)(PE{}), (lg)(LE{}), (plain_first::g)(pe), (plain_first::h)(&pe), (defined::g)(de), (friend_first::g)(fe),
      (friend_first::h)(&fe), (two::g)(we), (inst::g)(inst::E<int>{}), (inst::g)(inst::E<long>{}),
      (inst::flag)(inst::Tag<1>{}), (inst::flag)(inst::Tag<2>{}), (reach::g)(re),
      // Found by argument-dependent lookup only through an associated class.
      h(&pe), h(&fe), h(te)};
  int by_adl[] = {
      gmf(GE{}), pg(PE{}), lg(LE{}), g(pe), g(de), g(fe), g(we), g(te), g(inst::E<int>{}), g(inst::E<long>{}),
      flag(inst::Tag<1>{}), flag(inst::Tag<2>{}), g(re), dependent(pe), dependent(te), dependent(re),
      dependent(inst::E<int>{}),
      (exported::g)(exported::E{}), g(exported::E{}), (exported::h)(exported::F{}), h(exported::F{})};
  int n = 0;
  for (int x : by_name) {
    ++n;
    if (x != 9) return n;
  }
  n = 50;
  for (int x : by_adl) {
    ++n;
    if (x != 1) return n;
  }
  return uses_plain_first(pe) == 2 ? 0 : 100;
}
