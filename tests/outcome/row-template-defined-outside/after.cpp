struct S {
  template <class T> static const T v = 1;
};
const int *p = &S::v<int>;
template <class T> const T S::v;
