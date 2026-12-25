// [basic.link]/14, [module.interface]/5: a friend with internal linkage is not
// found by an importer, and a function that a friend declaration introduced and
// an `export` redeclares can be exported by a using-declaration (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: fef=Inputs/friend-export-forms.cppm
import fef;

struct Any { template <class T> Any(T &) {} };
namespace internal { int g(Any) { return 9; } }

int main() {
  if (g(internal::make()) != 9) return 1;
  if (internal::use(internal::make()) != 1) return 2;
  return (::g)(exported::E{}) == 1 ? 0 : 3;
}
