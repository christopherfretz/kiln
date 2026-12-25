//@ expect: run
//@ std: c++20
//@ module: named_only=Inputs/var-template-named-only.cppm
// WP-5674: as var-template-named-only-pch-run.cpp for a module interface and
// its importer. The interface unit's object comes first at the link, so an
// empty definition of what it only names would be the one kept.
import named_only;
[[gnu::destructor]] static void balanced() { if (made != gone) _Exit(50); }
int main() {
  unsigned long named = sizeof(plain<2>) + sizeof(inl<2>) + sizeof(kept<2>) + sizeof(M::in<2>) +
               sizeof(plain<4>) + sizeof(inl<4>) + sizeof(kept<4>) + sizeof(M::in<4>);
  if (!named || !names() || !only()) return 1;
  if (plain<1>.id != 1 || inl<1>.id != 1 || kept<1> != 1 || M::in<1>.id != 1) return 2;
  if (uses() != 8) return 3;
  return made == 6 ? 0 : 4;
}
