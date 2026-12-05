//@ args: -std=c++26
// WP-4098: `#pragma GCC visibility push(...)` does not apply to explicit
// instantiations (class, function, variable, member class/function/static
// data member, `extern template`), while explicit `__attribute__((visibility))`
// on an explicit instantiation and `#pragma GCC visibility` on primary
// templates and explicit class specializations still apply.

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

#pragma GCC visibility push(hidden)
template struct TV<int>;
#pragma GCC visibility pop

#pragma GCC visibility push(protected)
template struct TV<long>;
#pragma GCC visibility pop

template <class T> int fn(T x) { return (int)x; }
#pragma GCC visibility push(hidden)
template int fn<int>(int);
#pragma GCC visibility pop
#pragma GCC visibility push(protected)
template int fn<long>(long);
#pragma GCC visibility pop

template <class T> int var = 10;
#pragma GCC visibility push(hidden)
template int var<int>;
#pragma GCC visibility pop
#pragma GCC visibility push(protected)
template int var<long>;
#pragma GCC visibility pop

template <class T> struct TVMem {
  int m() { return 1; }
  struct Inner {
    int im() { return 2; }
  };
  static int s;
};
template <class T> int TVMem<T>::s = 99;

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
  static int s;
};
template <class T> int PrimaryHidden<T>::s = 1;
template <class T> int fn_ph() { return 1; }
template <class T> int var_ph = 1;
#pragma GCC visibility pop

template struct PrimaryHidden<int>;
template int fn_ph<int>();
template int var_ph<int>;

#pragma GCC visibility push(default)
template struct PrimaryHidden<long>;
template int fn_ph<long>();
template int var_ph<long>;
#pragma GCC visibility pop

template struct __attribute__((visibility("default"))) PrimaryHidden<short>;
template __attribute__((visibility("default"))) int fn_ph<short>();
template __attribute__((visibility("default"))) int var_ph<short>;

template <class T> struct AttrInst {
  void f() {}
};
template struct __attribute__((visibility("hidden"))) AttrInst<int>;

template <class T> struct SpecC {
  void f() {}
};
#pragma GCC visibility push(hidden)
template <> struct SpecC<int> {
  void f() {}
};
#pragma GCC visibility pop

template <class T> struct SpecMC {
  struct Inner {
    void im() {}
  };
};
#pragma GCC visibility push(hidden)
template <> struct SpecMC<int>::Inner {
  void im() {}
};
#pragma GCC visibility pop

template <class T> struct AfterSpec {
  void f() {}
};
template <> struct AfterSpec<int> {
  void f() {}
};
#pragma GCC visibility push(hidden)
template struct AfterSpec<int>;
#pragma GCC visibility pop

template <class T> struct AfterImp {
  void f() {}
};
void use_all() {
  SpecC<int>{}.f();
  SpecMC<int>::Inner{}.im();
  AfterSpec<int>{}.f();
  AfterImp<int>{}.f();
}
#pragma GCC visibility push(hidden)
template struct AfterImp<int>;
#pragma GCC visibility pop
