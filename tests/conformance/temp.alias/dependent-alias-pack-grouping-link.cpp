// WP-4574: an unused alias in the definition TU must leave the symbols
// unchanged so both references resolve.
//@ std: c++26
//@ expect: run
//@ args: %{test_dir}/Inputs/dependent-alias-pack-grouping.cpp
#include "Inputs/dependent-alias-pack-grouping.h"

int main() {
  return n2<int>(X<1L, 2L>{}) != 17 || nq<int>(ns::NW<1L, 2L>{}) != 25;
}
