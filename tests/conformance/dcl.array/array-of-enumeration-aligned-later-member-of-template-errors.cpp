// KNOWN DEVIATION (WP-6246), pinned as it is today: once the instantiation of a
// template has formed an array of an opaque enumeration that is accepted only because
// it was checked where it is written, before a definition raised the enumeration's
// alignment above its size, an array of that enumeration is an error as the type of a
// non-static data member, of a lambda's copy of a variable and of an argument of a
// class template. clang and GCC accept it (`sizeof(S<3>)` is 3); a class layout would
// give 8 here, and an error is better than a wrong size (WP-6345). A static member, a
// capture by reference and an array outside a class (`accepted`) are no errors.
//
//@ std: c++20
//@ skip(clang): accepts them, sizeof(S<3>) is 3
//@ skip(gcc): accepts them, sizeof(S<3>) is 3
//@ expect: compile-fail
//@ diag: 38 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 39 error "size of array element of type 'const E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 40 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 41 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 42 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 44 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 48 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 49 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 50 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 51 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 52 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 54 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 56 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 57 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 59 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 61 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 62 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 66 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 67 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 68 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 91 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 92 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 93 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
template <int N> struct S { E a[N]; };
template <int N> struct Const { const E a[N]; };
template <int N> struct Rows { E a[2][N]; };
template <class T> union Union { E a[sizeof(T)]; char c; };
template <int N> struct Named { typedef E A[N]; A a; };
template <class T> int local() {
  struct Local { E a[sizeof(T)]; };
  E outside[sizeof(T)];
  return sizeof(Local) + sizeof(outside);
}
template <int N> int copied() { E a[N] = {}; auto f = [a] { return a[0]; }; return sizeof(f); }
template <int N> int implicit() { E a[N] = {}; return [=] { return a[0]; }(); }
template <int N> int nested() { E a[N] = {}; return [&] { return [a] { return a[0]; }(); }(); }
template <int N> int reference() { E a[N] = {}; auto &r = a; auto f = [r] { return r[0]; }; return sizeof(f); }
template <class T> int copy(T &a) { auto f = [a] { return a[0]; }; return sizeof(f); }
template <int N> int deduced() { E a[N] = {}; return copy(a); }
template <int N> struct Anonymous { union { E a[N]; char c; }; };
template <class T> struct Parameter { T a; };
template <int N> int argument() { return sizeof(Parameter<E[N]>); }
template <class T> int parameter_of(T &) { return sizeof(Parameter<T>); }
template <int N> int deduced_argument() { E a[N]; return parameter_of(a); }
template <int N> int typeof_local() { E a[N]; struct Local { decltype(a) b; }; return sizeof(Local); }
template <int N> struct Alias { typedef E A[N]; static A a; };
template <int N> struct Typename { typename Alias<N>::A a; };
template <int N> struct Decltype { decltype(Alias<N>::a) a; };
template <class T> struct Pointee;
template <class T> struct Pointee<T *> { typedef T type; };
template <int N> E (&function())[N];
template <int N> struct Trait { typename Pointee<E (*)[N]>::type a; };
template <int N> struct Result { __remove_reference(decltype(function<N>())) a; };
template <int N> struct Constant { E a[3]; };
template <class T> int by_reference() {
  E a[sizeof(T)] = {};
  auto f = [&a] { return a[0]; };
  auto g = [&] { return a[0]; };
  auto h = [&c = a, p = a] { return c[0] + p[0]; };
  auto i = [=] { return sizeof(a); };
  return f() + g() + h() + i();
}
template <int N> struct Value { static constexpr int size = N; };
template <int N> struct Static { static E a[N]; };
template <int N> struct Pointer { E (*a)[N]; };
template <class T, int N> int accepted() {
  E a[N];
  delete[] new E[N];
  return sizeof(a) + Value<sizeof(E[N])>::size + sizeof(Static<N>::a) + sizeof(Pointer<N>) + by_reference<T>();
}
enum __attribute__((aligned(8))) E : char { X };
int ok = accepted<int, 3>();
int s = sizeof(S<3>), c = sizeof(Const<3>), r = sizeof(Rows<3>), u = sizeof(Union<int>), n = sizeof(Named<3>), l = local<int>();
int x = copied<3>() + implicit<3>() + nested<3>() + reference<3>() + deduced<3>() + sizeof(Anonymous<3>);
int y = argument<3>() + deduced_argument<3>() + typeof_local<3>();
int z = sizeof(Typename<3>) + sizeof(Decltype<3>) + sizeof(Trait<3>) + sizeof(Result<3>) + sizeof(Constant<3>);
struct Plain { Alias<3>::A a; };
int plain() { auto &a = function<3>(); return [a] { return a[0]; }(); }
Parameter<Alias<3>::A> parameter;
