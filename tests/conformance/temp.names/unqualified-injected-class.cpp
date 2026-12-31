// [temp.local]
//@ expect: compile-ok
//@ strict-diags

template<class T> struct V { V() {} };
struct L : V<int> {};
struct R : V<long> {};
struct D : L, R {
  struct X : V<char> { X() : V<char>() {} };
  struct V<char>* p;
  friend struct V<char>;
};
