struct S {
  template <class T> static const T v = 1;
};
int g() { return S::v<int>; }
template <class T> const T S::v;
