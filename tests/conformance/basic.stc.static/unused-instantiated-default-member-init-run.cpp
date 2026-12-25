// [basic.stc.static]/2, [class.base.init]/9 (WP-5909): a variable
// template specialization and a static data member of a class template
// specialization that are instantiated but not used otherwise start for
// what their default member initializers do; an instantiation that is not
// asked for does not.
//@ expect: run
//@ std: c++20
int count[8];
int start(int i) { return ++count[i]; }
template <int I> struct G { int f = start(I); };

template <class T> inline G<1> v1{};
template G<1> v1<int>;
template <class T> inline G<2> v2{};
int *use2() { return &v2<int>.f; }
template <class T> struct S { static inline G<3> a{}; static G<4> b; static G<5> c; };
template <class T> G<4> S<T>::b{};
template <class T> G<5> S<T>::c{};
template struct S<int>;
S<char> implicit; // does not instantiate the definition of `a`
template <class T> inline G<6> v6{};
template <> inline G<6> v6<int>{};

int main() {
  const int want[8] = {0, 1, 1, 1, 1, 1, 1, 0};
  for (int i = 0; i < 8; ++i)
    if (count[i] != want[i])
      return i + 1;
  return 0;
}
