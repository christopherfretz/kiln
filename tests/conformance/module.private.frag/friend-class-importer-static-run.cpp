// [temp.point]/7, [module.context]/1: an instantiation that the module's unit
// requires calls the friend of a class of the private module fragment, not the
// importer's `static` function with the same parameters (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: pvfw=Inputs/friend-class-importer-own.cppm
//@ stdout: 1 2 5 6
import pvfw;
extern "C" int printf(const char *, ...);
static int g(Hidden &) { return 5; }
static int g(Redeclared &) { return 6; }
int main() {
  printf("%d %d %d %d\n", in_hidden(), in_redeclared(), g(hidden()), g(redeclared()));
}
