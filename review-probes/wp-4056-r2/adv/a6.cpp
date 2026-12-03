// static local + address identity of class-scope fn spec; deeper nesting
template <class T> struct O {
  template <class U> struct I {
    template <class V> int* f() { static int s; return &s; }
    template <> int* f<int>() { static int s; return &s; }
  };
  template <> struct I<int> {
    template <class V> int* f() { static int s; return &s; }
    template <> int* f<int>() { static int s; return &s; }
  };
};
int* p1() { return O<long>::I<int>().f<int>(); }
int* p2() { return O<long>::I<char>().f<int>(); }
template struct O<long>::I<char>;
template struct O<long>;
