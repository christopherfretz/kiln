struct S {
  template <class T> static constexpr T v = 1;
};
const int *p = &S::v<int>;
template <class T> constexpr T S::v;
