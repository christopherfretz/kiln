// [temp.point]/7: a declared-only tag needs no definition to emit get().
//@ expect: run
//@ std: c++20
//@ args: -O0
#include "Inputs/held-tag.h"
int main() {
  return read({7}) != 16 || check({0}) != 2 || init({4}) != 7 || stored != 23;
}
