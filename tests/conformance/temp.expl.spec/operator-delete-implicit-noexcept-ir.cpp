// [temp.expl.spec], [basic.stc.dynamic.deallocation], [except.spec]/9:
// explicit specializations of member and global `operator delete` and
// `operator delete[]` templates without a written exception specification
// are implicitly non-throwing (`nounwind`) and emit the same mangled symbols
// as Clang.
//@ std: c++20
//@ expect: ir

struct S {
  template <class T> void operator delete(void *, T);
  template <class T> void operator delete[](void *, T);
};
template <> void S::operator delete<int>(void *, int) {}
template <> void S::operator delete[]<int>(void *, int) {}

template <class T> void operator delete(void *, T);
template <class T> void operator delete[](void *, T);
template <> void operator delete<int>(void *, int) {}
template <> void operator delete[]<int>(void *, int) {}
