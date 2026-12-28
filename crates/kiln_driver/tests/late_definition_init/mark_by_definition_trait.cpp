// What a type trait answers depends on a constant of the class that another
// declaration instantiates after the function is defined. `named` asks only for
// what the class is, and `before` has everything before that.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <bool B> struct Pick { using t = char; };
template <> struct Pick<true> { using t = int; };
template <int N> struct Poly { int k; };
template <> struct Poly<1> { virtual void g(); };
template <class T> struct Convertible { explicit(LATE(T)) constexpr Convertible(int) {} };
template <class T> struct Nothrow { Nothrow(int) noexcept(LATE(T)) {} };
template <class T> struct Assign { Assign &operator=(int) noexcept(LATE(T)); };
template <class T> struct Destroy { ~Destroy() noexcept(LATE(T)) {} };
template <class T> struct Base : Poly<LATE(T)> {};
template <class T> struct Polymorphic : Poly<LATE(T)> {};
template <class T> struct Constructible { Constructible(typename Pick<LATE(T)>::t *) {} };
template <class T> struct Layout { typename Pick<LATE(T)>::t k; };
template <class T> struct Named { char a[LATE(T) ? 1 : 2]; };
template <class T> struct Before { explicit(LATE(T)) constexpr Before(int) {} };
template <class T> struct X {
  static int convertible, nothrow, assign, destroy, base, polymorphic, constructible, layout, named, before;
};
#define DEFINE(name, ...) template <class T> int X<T>::name = __VA_ARGS__
DEFINE(convertible, __is_convertible(int, Convertible<T>));
DEFINE(nothrow, __is_nothrow_constructible(Nothrow<T>, int));
DEFINE(assign, __is_nothrow_assignable(Assign<T> &, int));
DEFINE(destroy, __is_nothrow_constructible(Destroy<T>));
DEFINE(base, __is_base_of(Poly<1>, Base<T>));
DEFINE(polymorphic, __is_polymorphic(Polymorphic<T>));
DEFINE(constructible, __is_constructible(Constructible<T>, int *));
DEFINE(layout, __is_layout_compatible(Layout<T>, Layout<char>));
DEFINE(named, __is_class(Named<T>) + __is_same(Named<T> *, int *));
DEFINE(before, __is_convertible(int, Before<T>));
Before<int> *first = new Before<int>(1);
using I = X<int>;
int r = I::convertible + I::nothrow + I::assign + I::destroy + I::base + I::polymorphic + I::constructible + I::layout +
        I::named + I::before;
constexpr int f() { return 7; }
int second = sizeof(Convertible<int>) + sizeof(Nothrow<int>) + sizeof(Assign<int>) + sizeof(Destroy<int>) + sizeof(Base<int>) +
             sizeof(Polymorphic<int>) + sizeof(Constructible<int>) + sizeof(Layout<int>) + sizeof(Named<int>);
int main() {
  return I::convertible * 1 + I::nothrow * 2 + I::assign * 4 + I::destroy * 8 + I::base * 16 + I::polymorphic * 32 +
         I::constructible * 64 + I::layout * 128;
}
