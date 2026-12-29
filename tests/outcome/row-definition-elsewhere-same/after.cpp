struct S {
  static const int v = 1;
};
struct M {
  template <class T> static T w;
};
const int *p = &S::v;
int g() { return M::w<int>; }
template <class U> U M::w;
int const S::v;
