// Another importer of nested-default-init-module-run.cpp's module: it uses
// the inner initializers too, and the outer ones.
import nested_default_init;
int user() {
  G<Id<1>> a{};
  H<Id<5>> h{};
  return *a.f.p + gd(Id<2>()) + gn(1) + *h.g.f.p + hd(Id<6>()) + gd(Id<8>()) + S9().a;
}
