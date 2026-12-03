// [cpp.pragma]: `#pragma GCC visibility push(default)` / `push(protected)`
// does not apply to explicit instantiations under `-fvisibility=hidden`
// (WP-4098).
//@ expect: ir
//@ args: -fvisibility=hidden
template <class T> struct TV {
  void f() {}
  struct Inner {
    void im() {}
  };
  static int s;
};
template <class T> int TV<T>::s = 7;

#pragma GCC visibility push(default)
template struct TV<int>;
#pragma GCC visibility pop

#pragma GCC visibility push(protected)
template struct TV<long>;
#pragma GCC visibility pop

template <class T> int fn(T x) { return (int)x; }
template <class T> int var = 3;
#pragma GCC visibility push(default)
template int fn<int>(int);
template int var<int>;
#pragma GCC visibility pop

template <class T> struct AttrDefault {
  void f() {}
};
template struct __attribute__((visibility("default"))) AttrDefault<int>;
