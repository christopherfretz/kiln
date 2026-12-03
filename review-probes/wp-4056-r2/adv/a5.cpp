// class-scope spec in a non-template class, and in a class-template partial spec
struct A {
  template <class U> int f() { return 1; }
  template <> int f<int>() { return 2; }
  template <class U> struct I {};
  template <> struct I<int> { virtual int v() { return 3; } };
};
template <class T, class U> struct P {};
template <class T> struct P<T, int> {
  template <class V> int f() { return 1; }
  template <> int f<int>() { return 4; }
  template <class V> static constexpr int c = 0;
  template <> constexpr int c<int> = 5;
};
int use() { A a; A::I<int> i; P<char, int> p; return a.f<int>() + i.v() + p.f<int>() + P<char,int>::c<int>; }
template struct P<long, int>;
