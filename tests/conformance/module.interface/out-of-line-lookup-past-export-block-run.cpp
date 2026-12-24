// [module.interface]/2, [basic.lookup.unqual]: an `export { }` block has no
// scope, so lookup in an out-of-line definition of a member declared inside it
// finds the names of using-directives after the block beside the block's own
// (WP-5997): in the interface unit, in an implementation unit, and in the
// bodies this importer instantiates and evaluates.
//@ expect: run
//@ std: c++20
//@ module: past_block=Inputs/out-of-line-export-block.cppm
//@ unit: Inputs/out-of-line-export-block-impl.cpp
import past_block;

int main() {
  char size[A::c<>()];
  int n = 0;
  int r[] = {S().f(), Q().f(), inside::f(), S::N().f(), S().t(0), P<int>().f(0),
             S().in_unit(), from_k, int(sizeof size)};
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
