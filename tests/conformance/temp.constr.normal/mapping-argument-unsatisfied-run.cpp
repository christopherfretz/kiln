// [temp.constr.normal]/1.4: concept arguments that are invalid only for the
// checked type and are written in terms of a template parameter are no error
// of the normal form: the constraint is not satisfied and another candidate
// is chosen, for member functions, deduction guides, member templates,
// requires-expressions, `if constexpr` and generic lambdas.
//@ std: c++20
//@ expect: run
template<class T> struct Rm { using type = T; };
template<class T> using rm_t = typename Rm<T>::type;
template<class A, class B> inline constexpr bool same_v = false; template<class A> inline constexpr bool same_v<A, A> = true;
template<class A, class B> concept Same = same_v<A, B>;
struct Z { }; struct It { using value_type = int; int operator*() const { return 0; } };
template<class T> concept HasV = requires { typename T::value_type; };
template<class T> concept Rd = HasV<rm_t<T>> && Same<typename rm_t<T>::value_type, int>;
template<class T> concept Rd2 = Same<typename rm_t<T>::value_type, int> || sizeof(T) > 100;
template<class T> struct Box { T t; Box(T x) : t(x) {} static int k() requires Rd2<T> { return 1; } static int k() { return 2; } };
template<class T> requires Rd2<T> Box(T) -> Box<T>;
template<class T> struct Outer { template<class U> requires Rd2<U> && Same<typename T::value_type, int> static int m(U) { return 1; } template<class U> static int m(U) { return 2; } };
template<Rd2 T> int f(T) { return 1; } int f(...) { return 2; }
template<class T> int g(T) { if constexpr (Rd2<T>) return 1; else return 2; }
template<class T> int h(T) requires requires { requires Rd2<rm_t<T>>; } { return 1; } template<class T> int h(T) { return 2; }
template<class T> concept Rec = requires(T t) { Box{t}; Box<T>::k(); f(t); h(t); } && Rd2<T>;
template<class T> int r(T) requires Rec<rm_t<T>> { return 1; } template<class T> int r(T) { return 2; }
auto l = []<class T>(T) requires Rd2<T> { return 1; };
template<class T> concept CallL = requires(T t) { l(t); };
int main() {
  if (Rd<Z> || Rd2<Z> || Rd2<int> || CallL<Z>) return 10;
  if (f(Z{}) != 2 || f(It{}) != 1) return 11;
  if (g(Z{}) != 2 || g(It{}) != 1) return 12;
  if (h(Z{}) != 2 || h(It{}) != 1) return 13;
  if (r(Z{}) != 2 || r(It{}) != 1) return 14;
  if (Outer<It>::m(Z{}) != 2 || Outer<It>::m(It{}) != 1) return 15;
  if (Box<Z>::k() != 2 || Box<It>::k() != 1) return 16;
  return 0;
}
