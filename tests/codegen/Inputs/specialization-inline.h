extern int destroyed;

template <class T> struct C {
  int v;
  C(int x = 1) : v(-1) {}
  ~C() {}
  operator int() const { return -1; }
  void f() {}
};

template <> C<int>::C(int);
template <> C<int>::~C();
template <> C<int>::operator int() const;
template <> void C<int>::f();
