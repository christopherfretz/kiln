// [temp.friend]/1.1 (WP-5992): in a class template, the friend
// `int N::f<int>(int &);` still names the specialization when a
// non-template function of the same type is declared between the class
// template and its instantiation.
//@ expect: run
//@ std: c++20
//@ stdout: 3
extern "C" int printf(const char *, ...);
namespace N {
template <class T> int f(T &);
}
template <class U> class S {
  int x = 3;
  friend int N::f<int>(int &);
};
namespace N {
int f(int &);
S<char> s;
template <class T> int f(T &) { return s.x; }
} // namespace N
int main() {
  int i = 0;
  printf("%d\n", N::f<int>(i));
}
