struct S {
  static const int v = 1;
};
const int *p = &S::v;
int const S::v;
