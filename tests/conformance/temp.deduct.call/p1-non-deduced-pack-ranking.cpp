// [over.match.best]: the conversion of each argument of a pack in a
// non-deduced context (p1-non-deduced-pack-conversion.cpp) ranks as it does
// for a parameter that is not a pack.
//@ std: c++17
//@ expect: compile-fail
//@ diag: 71:3 error "call to 'amb' is ambiguous"
//@ diag: 72:3 error "call to 'cross' is ambiguous"
template <int N> struct R { char c[N]; };
template <class...> struct List {};
template <class T> struct Int { using type = int; };
template <class T> struct Long { using type = long; };
struct B {};
struct D : B {};
template <class T> struct Base { using type = B; };
template <class T> struct Void { using type = void; };
struct Conv { operator int *() const; };
extern int i;
extern D d;

// Against a twin without a pack: the pack is less specialized.
template <class... P> R<1> twin(List<P...>, typename Int<P>::type *...);
template <class P> R<2> twin(List<P>, typename Int<P>::type *);
static_assert(sizeof(twin(List<int>(), nullptr)) == 2);
static_assert(sizeof(twin(List<int>(), Conv())) == 2);
static_assert(sizeof(twin(List<int, int>(), nullptr, nullptr)) == 1);
template <class... P> R<1> head(List<P...>, typename Int<P>::type *...);
template <class H, class... P>
R<2> head(List<H, P...>, typename Int<H>::type *, typename Int<P>::type *...);
static_assert(sizeof(head(List<int, long>(), nullptr, 0)) == 2);
static_assert(sizeof(head(List<>())) == 1);

// Against functions that are not templates.
template <class... P> R<1> plain(List<P...>, typename Int<P>::type *...);
R<2> plain(List<int>, void *);
static_assert(sizeof(plain(List<int>(), &i)) == 1);
static_assert(sizeof(plain(List<int>(), nullptr)) == 2);
template <class... P> R<1> nul(List<P...>, typename Int<P>::type *...);
R<2> nul(List<int>, decltype(nullptr));
static_assert(sizeof(nul(List<int>(), nullptr)) == 2);

// Against a template that deduces the argument's own type.
template <class... P> R<1> own(List<P...>, typename Int<P>::type *...);
template <class... P, class... T> R<2> own(List<P...>, T...);
static_assert(sizeof(own(List<int>(), nullptr)) == 2);
static_assert(sizeof(own(List<int>(), Conv())) == 2);
static_assert(sizeof(own(List<int>(), &i)) == 1);

// One element decides, or none does.
template <class... P> R<1> one(List<P...>, typename Int<P>::type *...);
template <class... P> R<2> one(List<P...>, typename Void<P>::type *...);
static_assert(sizeof(one(List<int, char>(), nullptr, &i)) == 1);
template <class... P> R<1> up(List<P...>, typename Base<P>::type *...);
template <class... P> R<2> up(List<P...>, typename Void<P>::type *...);
static_assert(sizeof(up(List<int, char>(), &d, nullptr)) == 1);

template <class T> struct First { using type = int; };
template <> struct First<int> { using type = long; };
template <class T> struct Second { using type = long; };
template <> struct Second<int> { using type = int; };
template <class... P> R<1> cross(List<P...>, typename First<P>::type...);
template <class... P> R<2> cross(List<P...>, typename Second<P>::type...);
template <class... P> R<1> amb(List<P...>, typename Int<P>::type *...);
template <class... P> R<2> amb(List<P...>, typename Long<P>::type *...);

void t() {
  // Both templates are viable with equal conversions.
  static_assert(sizeof(amb(List<int>(), &i)) == 1);
  // `nullptr` converts to `int *` and `long *` alike; `1` and `2` prefer
  // one template each.

  amb(List<int, char>(), nullptr, 0);
  cross(List<int, char>(), 1, 2);
}
