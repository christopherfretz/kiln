//@ expect: run
//@ std: c++20
// WP-5674: a variable whose initializer names an implicitly instantiated
// variable is initialized after it, also when that one is used again later and
// so waits in the queue of the end of the translation unit already: the
// initializer reads the value. [basic.start.dynamic]/1 leaves the order open;
// clang 22 and 19, g++ 13, 14 and 16 all give this one.
template<int N> struct S { int id; S() : id(N) {} };
template<class T> T v = T();
template<class T> struct Member { static T v; };
template<class T> T Member<T>::v = T();
template<class T> struct Inline { static inline T v = T(); };
// The initializer names `v<S<1>>` dependently ...
template<class U> int q = v<S<sizeof(U) - 3>>.id;
template<class U> int m = Member<S<sizeof(U) - 3>>::v.id;
template<class U> int i = Inline<S<sizeof(U) - 3>>::v.id;
template<class U> struct D { static int s; };
template<class U> int D<U>::s = v<S<sizeof(U) - 2>>.id;
int from_q = q<int>, from_m = m<int>, from_i = i<int>, from_s = D<int>::s;
// ... and not dependently.
template<class U> int q3 = v<S<3>>.id;
template<class U> int m3 = Member<S<3>>::v.id;
template<class U> int i3 = Inline<S<3>>::v.id;
int from_q3 = q3<int>, from_m3 = m3<int>, from_i3 = i3<int>;
// The later uses: a default argument, another variable's initializer, a
// function body, a default member initializer.
int argument(int a = v<S<1>>.id + Member<S<3>>::v.id) { return a; }
template<class U> int other = Member<S<1>>::v.id;
int body() { return Inline<S<1>>::v.id + v<S<2>>.id; }
struct Initializer { int a = v<S<3>>.id, b = Inline<S<3>>::v.id; };
int main() {
  if (argument() != 4 || other<int> != 1 || body() != 3 || Initializer().a != 3 || Initializer().b != 3) return 1;
  if (from_q != 1 || from_m != 1 || from_i != 1 || from_s != 2) return 2;
  if (from_q3 != 3 || from_m3 != 3 || from_i3 != 3) return 3;
}
