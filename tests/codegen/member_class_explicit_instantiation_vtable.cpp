// A member class's own explicit instantiation definition gives its
// vtable and RTTI weak_odr linkage, including in a TU with no uses.
template<class T> struct O {
  struct N { virtual int v() { return 2; } };
};
template struct O<int>::N;

template<class T> struct H {
  struct __attribute__((visibility("hidden"))) N { virtual int v(); };
};
template<class T> int H<T>::N::v() { return 3; }
template struct H<int>::N;
