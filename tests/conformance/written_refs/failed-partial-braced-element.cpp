// A partial specialization match whose written argument copy-initializes
// an array element from a braced list, with a scoped enumeration that no
// converting constructor of the element's class accepts, is a substitution
// failure in the immediate context ([temp.deduct.general]/8,
// [dcl.init.aggr]/4.2): the failed key's root has a `failed` slot for that
// argument and the rest not reached, rather than the list built over a
// recovered element. B1 initializes the element from a nested list
// (copy-list-initialization of the class); the _Build_FUN shape from a
// brace-elided array member of an aggregate (copy-initialization). The
// twins (an unscoped enumeration, an explicit and a deleted constructor, a
// non-array list, an aggregate element) fail or match as clang decides
// (WP-5119; reduced from real code).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-braced-element.refs

template <class T> T &&declval();
template <class...> using void_t = void;
template <class T> using Arr = T[];
struct SV { SV(const char *); };
struct SE { explicit SE(int); };
struct SD { SD(int) = delete; };
struct SI { SI(int); };
struct Agg { SV s; };
enum class X { a };
enum U { u };

template <class T, class Ti, class = void> struct B1 { static constexpr int v = 0; };
template <class T, class Ti>
struct B1<T, Ti, void_t<decltype(Arr<Ti>{{declval<T>()}})>> { static constexpr int v = 1; };
static_assert(B1<X, SV>::v == 0);
static_assert(B1<U, SV>::v == 0);
static_assert(B1<int, SE>::v == 0);
static_assert(B1<int, SD>::v == 0);
static_assert(B1<X, SI>::v == 0);
static_assert(B1<U, SI>::v == 1);
static_assert(B1<X, Agg>::v == 0);
static_assert(B1<const char *, Agg>::v == 1);

template <class Ti> struct Box { Ti m[1]; };
template <unsigned long I, class T, class Ti, class = void> struct Build {
  static constexpr int v = 0;
};
template <unsigned long I, class T, class Ti>
struct Build<I, T, Ti, void_t<decltype(Box<Ti>{{declval<T>()}})>> {
  static constexpr int v = 1;
};
static_assert(Build<0, X &&, SV>::v == 0);
static_assert(Build<0, int &&, SD>::v == 0);
static_assert(Build<0, int &&, SE>::v == 0);
static_assert(Build<0, const char *&&, SV>::v == 1);

template <class T, class Ti, class = void> struct B3 { static constexpr int v = 0; };
template <class T, class Ti>
struct B3<T, Ti, void_t<decltype(Ti{declval<T>()})>> { static constexpr int v = 1; };
static_assert(B3<X, SV>::v == 0);
static_assert(B3<int, SD>::v == 0);
static_assert(B3<int, SE>::v == 1);
static_assert(B3<X, Agg>::v == 0);
