// [cpp.pragma]: `#pragma GCC visibility push(...)` does not apply to
// explicit instantiations (WP-4098).
//@ expect: ir
template <class T> struct TV {
  void f() {}
  void g() {
    struct L {
      void m() {}
    };
    L{}.m();
  }
  struct Inner {
    void im() {}
  };
  static int s;
};
template <class T> int TV<T>::s = 7;

#pragma GCC visibility push(hidden)
template struct TV<int>;
#pragma GCC visibility pop

#pragma GCC visibility push(protected)
template struct TV<long>;
#pragma GCC visibility pop

template <class T> int fn(T x) { return (int)x; }
template <class T> int var = 3;
#pragma GCC visibility push(hidden)
template int fn<int>(int);
template int var<int>;
#pragma GCC visibility pop

template <class T> struct TVMem {
  int m() { return 1; }
  struct Inner {
    int im() { return 2; }
  };
  static int s;
};
template <class T> int TVMem<T>::s = 9;
#pragma GCC visibility push(hidden)
template int TVMem<int>::m();
template struct TVMem<int>::Inner;
template int TVMem<int>::s;
#pragma GCC visibility pop

template <class T> struct TVExt {
  void f() {}
};
#pragma GCC visibility push(hidden)
extern template struct TVExt<int>;
#pragma GCC visibility pop
template struct TVExt<int>;

extern template struct TVExt<long>;
#pragma GCC visibility push(hidden)
template struct TVExt<long>;
#pragma GCC visibility pop

#pragma GCC visibility push(hidden)
template <class T> struct PrimaryHidden {
  void f() {}
};
#pragma GCC visibility pop
#pragma GCC visibility push(default)
template struct PrimaryHidden<int>;
#pragma GCC visibility pop
template struct __attribute__((visibility("default"))) PrimaryHidden<long>;

template <class T> struct SpecC {
  void f() {}
};
#pragma GCC visibility push(hidden)
template <> struct SpecC<int> {
  void f() {}
};
#pragma GCC visibility pop
void use_spec() { SpecC<int>{}.f(); }
