// An enumerator whose value is a variable template's, computed from a nothrow
// trait (WP-5832), through a module's declaration image (`-fkiln-bmi-image`).
//@ std: c++20
//@ expect: run
//@ module: nothrow_trait_enumerator=Inputs/nothrow_trait_enumerator.cppm
//@ args: -fkiln-bmi-image
//@ requires: bmi-image
//@ skip(clang): kiln-only flags
//@ xfail(kiln): WP-6541: the importer stops with an internal error on an enumerator whose value names a variable template specialization
import nothrow_trait_enumerator;

int bound[enumerator];
int main() { return trait<char> && sizeof(bound) == sizeof(int) ? 0 : 1; }
