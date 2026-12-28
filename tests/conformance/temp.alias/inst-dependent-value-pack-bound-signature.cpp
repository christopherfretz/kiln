// [temp.alias]/3, [temp.variadic]/5: an alias argument whose value needs an
// array bound over the pack, in the signature of a function template called
// with explicit arguments (WP-6040). clang fails the substitution of every
// `f` ("expression contains unexpanded parameter pack"), kiln does not:
//             kiln before WP-5845     kiln      clang
//             at 19         at 22     19, 22    19 and 22
//   param     crash         1         1         rejects
//   param2    rejects       2         2         rejects
//   inalias   crash         1         1         rejects
//   aliaspack crash         1         1         rejects
//   ret       crash         1         1         rejects
//   sig       crash         1         1         rejects
//@ expect: run
//@ std: c++20
//@ oracle: none
//@ xfail(clang): an array bound over an unexpanded pack is a substitution failure (WP-6040)
//@ stdout: 1 2 1 1 1 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <class T> struct Hold { T v; };
template <class T> using Id = T;
template <class...> struct L {};
template <class... T> using Lt = L<T...>;
struct A { int x; };
struct A2 { int x; };
int ov(long) { return 1; }
int ov(char) { return 2; }
int lv(L<long>) { return 1; }
int lv(L<char>) { return 2; }

template <class... T> int param(Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, long, char>... v) { return (ov(v) + ...); }
template <class... T> int inalias(Id<Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, long, char>>... v) { return (ov(v) + ...); }
template <class... T> int aliaspack(Lt<Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, long, char>...> v) { return lv(v); }
template <class... T> L<Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, long, char>...> ret() { return {}; }
template <class... T> int sig(L<Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, long, char>...> v) { return lv(v); }

int main() {
  printf("%d %d %d %d %d %d\n", param<A>(1), param<A, A2>(1, 1), inalias<A>(1),
         aliaspack<A>({}), lv(ret<A>()), sig<A>({}));
}
