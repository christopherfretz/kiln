// Another declaration needed the specialization after `f` was defined, so a
// partial specialization matches that would not have matched before. What the
// choice computed is part of the specialization. One that reads only the type
// (`plain`, `sized`) leaves no mark, whoever needed it first.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <bool> struct If {};
template <> struct If<true> { using type = void; };
template <class T> concept C = LATE(T) != 0;
template <class T> struct Requires { static constexpr int v = 1; };
template <class T> requires(LATE(T) != 0) struct Requires<T> { static constexpr int v = 2; };
template <class T> struct Concept { static constexpr int v = 1; };
template <C T> struct Concept<T> { static constexpr int v = 2; };
template <class T, class = void> struct Enable { static constexpr int v = 1; };
template <class T> struct Enable<T, typename If<LATE(T)>::type> { static constexpr int v = 2; };
template <class T, class = void> struct Bound { static constexpr int v = 1; };
template <class T> struct Bound<T, decltype(void((char (*)[LATE(T) ? 1 : -1])0))> { static constexpr int v = 2; };
template <class T> constexpr int variable = 1;
template <class T> requires(LATE(T) != 0) constexpr int variable<T> = 2;
template <class T> struct Outer {
  template <class U> struct Inner { static constexpr int v = 1; };
  template <class U> requires(LATE(U) != 0) struct Inner<U> { static constexpr int v = 2; };
};
template <class T, class = void> struct Plain { static constexpr int v = 1; };
template <class T> struct Plain<T, typename If<sizeof(T) == 4>::type> { static constexpr int v = 2; };
template <class T> struct Sized { static constexpr int v = 1; };
template <class T> requires(sizeof(T) == 4) struct Sized<T> { static constexpr int v = 2; };
template <class T> struct X {
  static int by_requires, by_concept, by_enable, by_bound, by_variable, by_member, plain, sized;
};
#define DEFINE(name, ...) template <class T> int X<T>::name = __VA_ARGS__
DEFINE(by_requires, Requires<T>::v);
DEFINE(by_concept, Concept<T>::v);
DEFINE(by_enable, Enable<T>::v);
DEFINE(by_bound, Bound<T>::v);
DEFINE(by_variable, variable<T>);
DEFINE(by_member, Outer<T>::template Inner<T>::v);
DEFINE(plain, Plain<T>::v);
DEFINE(sized, Sized<T>::v);
using I = X<int>;
int r = I::by_requires + I::by_concept + I::by_enable + I::by_bound + I::by_variable + I::by_member + I::plain + I::sized;
constexpr int f() { return 7; }
int second() {
  return Requires<int>::v + Concept<int>::v + Enable<int>::v + Bound<int>::v + variable<int> + Outer<int>::Inner<int>::v +
         Plain<int>::v + Sized<int>::v;
}
int main() { return r; }
