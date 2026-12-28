// The answer of a type trait depends on a `noexcept` or `explicit` of a
// function that the trait chooses, computed where another declaration used
// that function after `f` was defined.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <class T> struct Nothrow {
  Nothrow(int) noexcept(LATE(T)) {}
  Nothrow &operator=(int) noexcept(LATE(T)) { return *this; }
  operator int() const noexcept(LATE(T)) { return 1; }
  ~Nothrow() noexcept(LATE(T)) {}
};
template <class T> struct Template {
  template <class U> Template(U) noexcept(LATE(U)) {}
};
template <class T> struct Default { Default() noexcept(LATE(T)) {} };
template <class T> struct Derived : Default<T> {};
template <class T> struct Member { Default<T> d[2]; };
template <class T> struct Unused { Unused() {} Unused(int) noexcept(LATE(T)) {} };
template <class T> struct X { static int construct, assign, convert, destroy, specialized, base, member, kind; };
#define DEFINE(name, ...) template <class T> int X<T>::name = __VA_ARGS__
DEFINE(construct, __is_nothrow_constructible(Nothrow<T>, int));
DEFINE(assign, __is_nothrow_assignable(Nothrow<T> &, int));
DEFINE(convert, __is_nothrow_constructible(int, const Nothrow<T> &));
DEFINE(destroy, __is_nothrow_constructible(Nothrow<T>, const Nothrow<T> &));
DEFINE(specialized, __is_nothrow_constructible(Template<T>, T));
DEFINE(base, __is_nothrow_constructible(Derived<T>));
DEFINE(member, __is_nothrow_constructible(Member<T>));
DEFINE(kind, __is_class(Unused<T>));
using I = X<int>;
int r = I::construct + I::assign + I::convert + I::destroy + I::specialized + I::base + I::member + I::kind;
constexpr int f() { return 7; }
extern Nothrow<int> n;
int second = noexcept(Nothrow<int>(1)) + noexcept(n = 1) + noexcept(int(n)) + noexcept(n.~Nothrow()) +
             noexcept(Template<int>(1)) + noexcept(Default<int>()) + noexcept(Unused<int>(1));
int main() { return r + second * 10; }
