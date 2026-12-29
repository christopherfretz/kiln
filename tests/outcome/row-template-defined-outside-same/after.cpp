struct S {
  template <class T> static const T v = 1;
};
template <class T> const T S::v;
const int *p = &S::v<int>;
