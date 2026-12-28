// [class.abstract]/3, [temp.deduct.general]/8, [expr.prim.req.general]/5: each
// way to make an object of an abstract class is a substitution failure, so a
// constraint is not satisfied and a candidate drops out: a cast of a call's
// result, a converted operand of the conditional operator, and the elements of
// a std::initializer_list (WP-5869). For a concrete class (D) each is valid.
//@ std: c++20
namespace std {
using size_t = decltype(sizeof(0));
template <class E> class initializer_list {
  const E *b;
  size_t n;

public:
  constexpr initializer_list() : b(nullptr), n(0) {}
};
}
struct Z {
  Z(int = 0);
  Z(const Z &);
  virtual void f() = 0;
};
struct D : Z {
  D(int = 0);
  D(const D &);
  void f();
};
struct DD : D {};
template <class T> T make();
template <class T> void list(std::initializer_list<T>);

template <class T> concept StaticCast = requires { static_cast<T>(make<T>()); };
template <class T> concept Functional = requires { T(make<T>()); };
template <class T> concept CStyle = requires { (T)make<T>(); };
template <class T> concept ConditionalInt = requires(bool b) { b ? 1 : make<T>(); };
template <class T, class U> concept ConditionalSliced = requires(bool b, U &u) { b ? make<T>() : u; };
template <class T> concept List = requires { list<T>({1, 2}); };
template <class T> concept ListCopied = requires(T &t) { list<T>({t, t}); };
template <class T> concept ListTemporary = requires { std::initializer_list<T>{1, 2}; };
template <class T> concept Sizeof = requires { sizeof(T(make<T>())); };
template <class T> concept Noexcept = requires { noexcept(T(make<T>())); };

static_assert(!StaticCast<Z> && StaticCast<D>);
static_assert(!Functional<Z> && Functional<D>);
static_assert(!CStyle<Z> && CStyle<D>);
static_assert(!ConditionalInt<Z> && ConditionalInt<D>);
static_assert(!ConditionalSliced<Z, D> && ConditionalSliced<D, DD>);
static_assert(!List<Z> && List<D>);
static_assert(!ListCopied<Z> && ListCopied<D>);
static_assert(!ListTemporary<Z> && ListTemporary<D>);
static_assert(!Sizeof<Z> && Sizeof<D>);
static_assert(!Noexcept<Z> && Noexcept<D>);

template <class T> constexpr auto cast(T *) -> decltype(static_cast<T>(make<T>()), 1) { return 1; }
template <class T> constexpr int cast(...) { return 2; }
template <class T> constexpr auto conditional(T *) -> decltype(true ? 1 : make<T>(), 1) { return 1; }
template <class T> constexpr int conditional(...) { return 2; }
template <class T> constexpr auto elements(T *) -> decltype(std::initializer_list<T>{1, 2}, 1) { return 1; }
template <class T> constexpr int elements(...) { return 2; }
static_assert(cast<Z>(0) == 2 && cast<D>(0) == 1);
static_assert(conditional<Z>(0) == 2 && conditional<D>(0) == 1);
static_assert(elements<Z>(0) == 2 && elements<D>(0) == 1);

// No object of Z is made.
template <class T> concept Reference = requires { static_cast<const T &>(make<T &>()); };
template <class T> concept TwoLvalues = requires(bool b, T &t, D &d) { b ? t : d; };
template <class T> concept EmptyList = requires { std::initializer_list<T>{}; };
template <class T> concept Pointers = requires(T &t) { list<T *>({&t, &t}); };
static_assert(Reference<Z> && TwoLvalues<Z> && EmptyList<Z> && Pointers<Z>);
