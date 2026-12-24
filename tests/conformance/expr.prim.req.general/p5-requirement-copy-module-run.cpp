// [temp.over.link]/5: as p5-requirement-copy-pch-run.cpp, with the first
// function template imported from a module.
//@ std: c++20
//@ expect: run
//@ module: copies=Inputs/p5-requirement-copy-module.cppm
//@ requires: clang>=22
import copies;
template <class T> int h(typename M<Z>::template A<T> *) { return 2; }
template <class T> int m(typename Mem<Z>::template A<T> *) { return 2; }
int main() {
  if (from_y() * 10 + h<Z>((V<false> *)nullptr) != 12) return 1;
  if (h<Z>((V<true> *)nullptr) != 1) return 2;
  if (from_mem() * 10 + m<Z>((V<false> *)nullptr) != 12) return 3;
}
