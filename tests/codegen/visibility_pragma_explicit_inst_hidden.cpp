//@ args: -std=c++26 -fvisibility=hidden
// WP-4098 under `-fvisibility=hidden`: `#pragma GCC visibility push(default)`
// or `push(protected)` does not override explicit instantiations, whereas
// explicit `__attribute__((visibility("default")))` and `#pragma GCC visibility
// push(default)` on primary templates and explicit class specializations do.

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
template <class T> int TV<T>::s = 42;

#pragma GCC visibility push(default)
template struct TV<int>;
#pragma GCC visibility pop

#pragma GCC visibility push(protected)
template struct TV<long>;
#pragma GCC visibility pop

template <class T> int fn(T x) { return (int)x; }
#pragma GCC visibility push(default)
template int fn<int>(int);
#pragma GCC visibility pop

template <class T> int var = 10;
#pragma GCC visibility push(default)
template int var<int>;
#pragma GCC visibility pop

template <class T> struct TVMem {
  int m() { return 1; }
  struct Inner {
    int im() { return 2; }
  };
  static int s;
};
template <class T> int TVMem<T>::s = 99;

#pragma GCC visibility push(default)
template int TVMem<int>::m();
template struct TVMem<int>::Inner;
template int TVMem<int>::s;
#pragma GCC visibility pop

#pragma GCC visibility push(default)
template <class T> struct PrimaryDefault {
  void f() {}
};
#pragma GCC visibility pop
template struct PrimaryDefault<int>;

template <class T> struct AttrDefault {
  void f() {}
};
template struct __attribute__((visibility("default"))) AttrDefault<int>;

template <class T> struct SpecDef {
  void f() {}
};
#pragma GCC visibility push(default)
template <> struct SpecDef<int> {
  void f() {}
};
#pragma GCC visibility pop

void use_spec() { SpecDef<int>{}.f(); }
