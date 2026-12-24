// [temp.local]/1: the injected-class-name `Holder`, written as the argument
// of a type-constraint for a template template parameter, names the class
// template, as in the requires-clause form: the argument is checked as the
// template, and not as the type (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 1 1
template <class T, template <class> class C> concept Fits = sizeof(C<T>) >= 1;
template <class T, class C> concept Whole = sizeof(C) >= 1;

template <class Z> struct Holder {
  template <Fits<Holder> T> static int head(T) { return 1; }
  template <class T> requires Fits<T, Holder> static int clause(T) { return 2; }
  static int abbreviated(Fits<Holder> auto) { return 3; }
  template <Fits<Holder> T> friend int nonmember(T, Holder) { return 4; }
  template <Fits<Holder> T> static int outside(T);
  // For a type parameter it is the class.
  template <Whole<Holder> T> static int whole(T) { return 6; }
  template <class T> static constexpr bool compound = requires(T t) { { t } -> Fits<Holder>; };
};
template <class Z> template <Fits<Holder> T> int Holder<Z>::outside(T) { return 5; }

// The injected-class-name of a specialization, as here and as inherited by
// `Derived`, is not made the template: an unused one is no error
// (kiln rejects a use, clang does not).
template <> struct Holder<long> {
  template <Fits<Holder> T> static int unused(T);
};
struct Derived : Holder<long> {
  template <Fits<Holder> T> static int unused2(T);
};
// A braced constant beside an unevaluated operand.
template <class T, int N> concept Is = N == 7;
template <class Z> struct Seven { static constexpr int value = 7; };
template <class T> constexpr bool braced = requires(T t) { { t } -> Is<{Seven<int>::value}>; };

extern "C" int printf(const char *, ...);
int main() {
  typedef Holder<char> H;
  printf("%d %d %d %d %d %d %d %d\n", H::head(0), H::clause(0), H::abbreviated(0),
         nonmember(0, H()), H::outside(0), H::whole(0), H::compound<int> ? 1 : 0, braced<int> ? 1 : 0);
}
