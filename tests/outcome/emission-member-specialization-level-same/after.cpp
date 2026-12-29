template<class T> struct S {
  template<class U> int f() { return 0; }
  template<> int f<int>() { return 2; }
};
template struct S<char>;
