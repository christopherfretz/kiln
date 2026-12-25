// A reference initialized from a list of one element of a similar type, in functions and
// templates of a header: as text, and in the -pch-run and -module-run tests through a
// precompiled header and a module, with the same result (WP-6525).
//@ expect: run
//@ std: c++20
//@ stdout: 1111111
#include "Inputs/reference-similar-element.h"
extern "C" int printf(const char *, ...);
int main() {
  int *q = nullptr;
  printf("%d%d%d%d%d%d%d\n", &back(q) == &q, &template_back(q) == &q, local<int>(), non_dependent<int>(),
         nested<int>(), argument<int>(), member<int>());
}
