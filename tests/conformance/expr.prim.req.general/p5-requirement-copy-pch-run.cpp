// [temp.over.link]/5: `M<Y>::A<T>` read from a precompiled header and
// `M<Z>::A<T>` formed after it are two types, `M<Y>::A<T>` formed after it
// the same one: the header keeps the levels of the requires-expression.
// `Mem` names a member of the class template in the place of its parameter.
//@ std: c++20
//@ expect: run
//@ pch: Inputs/p5-requirement-copy-pch.h
//@ requires: clang>=22
template <class T> int h(typename M<Z>::template A<T> *) { return 2; }
template <class T> int one(typename M<Y>::template A<T> *) { return 1; }
template <class T> int m(typename Mem<Z>::template A<T> *) { return 2; }
int main() {
  if (from_y() * 10 + h<Z>((V<false> *)nullptr) != 12) return 1;
  if (h<Z>((V<true> *)nullptr) != 1 || one<Z>((V<true> *)nullptr) != 1) return 2;
  if (from_mem() * 10 + m<Z>((V<false> *)nullptr) != 12) return 3;
}
