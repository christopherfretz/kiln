// reference-similar-element-text-run.cpp through a precompiled header (WP-6525).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/reference-similar-element.h
//@ stdout: 1111111
extern "C" int printf(const char *, ...);
int main() {
  int *q = nullptr;
  printf("%d%d%d%d%d%d%d\n", &back(q) == &q, &template_back(q) == &q, local<int>(), non_dependent<int>(),
         nested<int>(), argument<int>(), member<int>());
}
