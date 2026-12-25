// [temp.point]/7, [module.context]/1: an instantiation that the module's unit
// requires calls the friend of a class of the private module fragment, not the
// importer's own function with the same parameters, also with the template in a
// partition (WP-6408). A module with a private fragment shall have one unit
// ([module.private.frag]/1, no diagnostic required); this pins what kiln and
// clang do with it.
//@ expect: run
//@ std: c++20
//@ module: pvfp:part=Inputs/friend-class-importer-own-part.cppm
//@ module: pvfp=Inputs/friend-class-importer-own-primary.cppm
//@ stdout: 1 5
import pvfp;
extern "C" int printf(const char *, ...);
static int g(Hidden &) { return 5; }
int main() { printf("%d %d\n", in_hidden(), g(hidden())); }
