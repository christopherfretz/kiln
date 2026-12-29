struct S {
  template <class T> static T v;
};
int g() { return S::v<int>; }
template <class T> T S::v;
