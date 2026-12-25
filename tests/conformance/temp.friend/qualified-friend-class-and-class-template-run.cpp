// [class.friend]/3, [temp.friend]/1.1 (WP-5992): a qualified friend class,
// `friend class ::acme::Y;`, and a qualified friend class template,
// `template <class T> friend class ::acme::Z;`, are granted access, in a
// class and in a class template. The denied sibling holds the classes that
// are not.
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4
extern "C" int printf(const char *, ...);
namespace acme {
class Y;
template <class T> class Z;
} // namespace acme
class S {
  friend class ::acme::Y;
  template <class T> friend class ::acme::Z;
  static const int n = 1;
};
template <class U> class D {
  friend class ::acme::Y;
  template <class T> friend class ::acme::Z;
  static const int n = 3;
};
namespace acme {
class Y {
public:
  static int s() { return S::n; }
  static int d() { return D<int>::n; }
};
template <class T> class Z {
public:
  static int s() { return S::n + 1; }
  static int d() { return D<T>::n + 1; }
};
} // namespace acme
int main() {
  printf("%d %d %d %d\n", acme::Y::s(), acme::Z<int>::s(), acme::Y::d(), acme::Z<int>::d());
}
