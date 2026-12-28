// reference-similar-element-text-run.cpp through a module (WP-6525).
//@ module: reference_similar_element=Inputs/reference_similar_element.cppm
//@ std: c++20
//@ expect: run
//@ stdout: 1111111
import reference_similar_element;
extern "C" int printf(const char *, ...);
int main() {
  int *q = nullptr;
  printf("%d%d%d%d%d%d%d\n", &back(q) == &q, &template_back(q) == &q, local<int>(), non_dependent<int>(),
         nested<int>(), argument<int>(), member<int>());
}
