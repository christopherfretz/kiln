// [temp.deduct.call]/1, [temp.deduct.type]/5: a trailing function parameter
// pack whose pattern names its template parameters in non-deduced contexts
// only takes no part in deduction. Its arguments are converted to the
// substituted element types by overload resolution, so one that needs a
// conversion (`nullptr`, a class with a conversion function, a lambda) must
// not make the template fail. Each `static_assert` names the chosen overload:
// 1 the template with the pack, 2 the fallback.
//@ std: c++20
using VF = void (*)(int);
template <int N> struct R { char c[N]; };
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class T> struct Fn { using type = void(int); };
template <class T> struct TI { using type = T; };
template <class T> using TI_t = typename TI<T>::type;
template <class T> using Keep = T *;
template <class> using Drop = int *;
template <class> using DropE = int;
template <class T> T mk();
struct B {};
struct D : B {};
template <class T> struct Bs { using type = B; };
struct Conv { operator int *() const; };
struct ConvAny { template <class T> operator T *() const; };
struct Explicit { explicit operator int *() const; };
template <class T> struct Wrap { Wrap(int); };
struct Str { Str(const char *); };
template <class T> struct St { using type = Str; };
extern int i, arr[3];
extern const int ci;
extern double d;
extern D dobj;
auto lam = [](int) {};
void fn(int);

template <class... P> R<1> box(List<P...>, typename Box<P>::type *...);
R<2> box(...);
static_assert(sizeof(box(List<int>(), nullptr)) == 1);
static_assert(sizeof(box(List<int>(), 0)) == 1);
static_assert(sizeof(box(List<int>(), Conv())) == 1);
static_assert(sizeof(box(List<int>(), ConvAny())) == 1);
static_assert(sizeof(box(List<int>(), arr)) == 1);
static_assert(sizeof(box(List<int>(), &i)) == 1);
static_assert(sizeof(box(List<int, long>(), &i, Conv())) == 1);
static_assert(sizeof(box(List<int, long>(), nullptr, &i)) == 1);
static_assert(sizeof(box(List<>())) == 1);
// No conversion to the element type.
static_assert(sizeof(box(List<int>(), &d)) == 2);
static_assert(sizeof(box(List<int>(), &ci)) == 2);
static_assert(sizeof(box(List<int>(), 1)) == 2);
static_assert(sizeof(box(List<int>(), Explicit())) == 2);
static_assert(sizeof(box(List<int, long>(), nullptr, &d)) == 2);
static_assert(sizeof(box(List<int, long>(), &d, nullptr)) == 2);
// More or fewer arguments than the pack has elements.
static_assert(sizeof(box(List<int>(), nullptr, nullptr)) == 2);
static_assert(sizeof(box(List<int, long>(), nullptr)) == 2);
static_assert(sizeof(box(List<>(), nullptr)) == 2);

template <class... P> R<1> cref(List<P...>, typename Box<P>::type *const &...);
R<2> cref(...);
static_assert(sizeof(cref(List<int>(), nullptr)) == 1);
static_assert(sizeof(cref(List<int>(), arr)) == 1);
template <class... P> R<1> rref(List<P...>, typename Box<P>::type *&&...);
R<2> rref(...);
static_assert(sizeof(rref(List<int>(), nullptr)) == 1);
static_assert(sizeof(rref(List<int>(), arr)) == 1);
static_assert(sizeof(rref(List<int>(), &i)) == 1);

template <class... P> R<1> fun(List<P...>, typename Fn<P>::type *...);
R<2> fun(...);
static_assert(sizeof(fun(List<int>(), lam)) == 1);
static_assert(sizeof(fun(List<int>(), nullptr)) == 1);
static_assert(sizeof(fun(List<int>(), fn)) == 1);
static_assert(sizeof(fun(List<int>(), &d)) == 2);
template <class... P> R<1> par(List<P...>, void (*...p)(TI_t<P>));
R<2> par(...);
static_assert(sizeof(par(List<int>(), lam)) == 1);
static_assert(sizeof(par(List<int>(), nullptr)) == 1);
static_assert(sizeof(par(List<int>(), fn)) == 1);

template <class... P> R<1> ident(List<P...>, TI_t<P> *...);
R<2> ident(...);
static_assert(sizeof(ident(List<int>(), nullptr)) == 1);
static_assert(sizeof(ident(List<int>(), Conv())) == 1);
template <class... P> R<1> decl(List<P...>, decltype(mk<P>()) *...);
R<2> decl(...);
static_assert(sizeof(decl(List<int>(), nullptr)) == 1);
static_assert(sizeof(decl(List<int>(), Conv())) == 1);
template <class... P> R<1> comma(List<P...>, decltype(P(), int()) *...);
R<2> comma(...);
static_assert(sizeof(comma(List<int>(), nullptr)) == 1);

// An alias template that drops the parameter, or keeps one that is itself
// non-deduced; `Keep<P>` is `P *` and deduces.
template <class... P> R<1> drop(List<P...>, Drop<P>...);
R<2> drop(...);
static_assert(sizeof(drop(List<char>(), nullptr)) == 1);
static_assert(sizeof(drop(List<char>(), Conv())) == 1);
static_assert(sizeof(drop(List<char>(), &d)) == 2);
template <class... P> R<1> drope(List<P...>, DropE<P> *...);
R<2> drope(...);
static_assert(sizeof(drope(List<char>(), nullptr)) == 1);
template <class... P> R<1> keepnd(List<P...>, Keep<TI_t<P>>...);
R<2> keepnd(...);
static_assert(sizeof(keepnd(List<int>(), nullptr)) == 1);
template <class... P> R<1> keep(List<P...>, Keep<P>...);
R<2> keep(...);
static_assert(sizeof(keep(List<int>(), nullptr)) == 2);
static_assert(sizeof(keep(List<int>(), &i)) == 1);

template <class... P> R<1> base(List<P...>, typename Bs<P>::type *...);
R<2> base(...);
static_assert(sizeof(base(List<int, char>(), &dobj, nullptr)) == 1);
template <class... P> R<1> wrap(List<P...>, Wrap<typename Box<P>::type>...);
R<2> wrap(...);
static_assert(sizeof(wrap(List<int>(), 1)) == 1);
static_assert(sizeof(wrap(List<int>(), "")) == 2);
template <class... P> R<1> str(List<P...>, const typename St<P>::type &...);
R<2> str(...);
static_assert(sizeof(str(List<int>(), "x")) == 1);
template <class... P> R<1> memptr(List<P...>, typename Box<P>::type B::*...);
R<2> memptr(...);
static_assert(sizeof(memptr(List<int>(), nullptr)) == 1);

// Non-type and template template packs.
template <int...> struct Ints {};
template <int... N> R<1> arrs(Ints<N...>, int (*...p)[N + 1]);
R<2> arrs(...);
static_assert(sizeof(arrs(Ints<1, 2>(), nullptr, nullptr)) == 1);
template <int... N> R<1> arrd(Ints<N...>, int (*...p)[N]);
R<2> arrd(...);
static_assert(sizeof(arrd(Ints<1, 2>(), nullptr, nullptr)) == 2);
template <template <class> class...> struct Tmpls {};
template <template <class> class... C> R<1> tmpl(Tmpls<C...>, typename C<int>::type *...);
R<2> tmpl(...);
static_assert(sizeof(tmpl(Tmpls<TI, Box>(), nullptr, Conv())) == 1);

// A pattern that also names a parameter it deduces still deduces.
template <class T, class U> struct Pair {};
template <class... P> R<1> mixed(List<P...>, Pair<P, typename Box<P>::type> *...);
R<2> mixed(...);
extern Pair<char, int> pr;
static_assert(sizeof(mixed(List<char>(), &pr)) == 1);
static_assert(sizeof(mixed(List<char>(), nullptr)) == 2);

// The pack given explicitly in part and extended by deduction.
static_assert(sizeof(box<int>(List<int, long>(), nullptr, Conv())) == 1);
static_assert(sizeof(box<int>(List<int, long, char>(), Conv(), &i, nullptr)) == 1);

// Two packs of one pattern: the lengths must agree.
template <class T, class U> struct Two { using type = int; };
template <class... P, class... Q>
R<1> two(List<P...>, List<Q...>, typename Two<P, Q>::type *...);
R<2> two(...);
static_assert(sizeof(two(List<int, char>(), List<long, char>(), nullptr, 0)) == 1);
static_assert(sizeof(two(List<int, char>(), List<long>(), nullptr, 0)) == 2);

// A failure forming one element's type is a substitution failure.
template <class T> struct Only {};
template <> struct Only<long> { using type = int; };
template <class... P> R<1> soft(List<P...>, typename Only<P>::type *...);
R<2> soft(...);
static_assert(sizeof(soft(List<long, long>(), nullptr, nullptr)) == 1);
static_assert(sizeof(soft(List<long, int>(), nullptr, nullptr)) == 2);

// A pack that is not last takes part in the arity only: which arguments
// belong to which pack is known from the substituted function type.
template <class... P>
R<1> twice(List<P...>, typename Box<P>::type *..., typename Box<P>::type *...);
R<2> twice(...);
static_assert(sizeof(twice(List<char>(), &i, &i)) == 1);
static_assert(sizeof(twice(List<char>(), &i, nullptr)) == 1);
static_assert(sizeof(twice(List<char>(), Conv(), nullptr)) == 1);
static_assert(sizeof(twice(List<char, char>(), &i, &i, &i, &i)) == 1);
static_assert(sizeof(twice(List<char>(), &i)) == 2);
static_assert(sizeof(twice(List<char>(), &i, &i, &i)) == 2);
extern long l;
template <class> using DropL = long *;
template <class... P> R<1> drops(List<P...>, DropL<P>..., Drop<P>...);
R<2> drops(...);
static_assert(sizeof(drops(List<char>(), &l, &i)) == 1);
static_assert(sizeof(drops(List<char>(), nullptr, nullptr)) == 1);
static_assert(sizeof(drops(List<char>(), &i, &l)) == 2);
static_assert(sizeof(drops(List<char>(), &l)) == 2);

// A default argument before the pack, and no argument left for the pack.
template <class... P> R<1> defaulted(List<P...>, int = 0, typename Box<P>::type *...);
R<2> defaulted(...);
static_assert(sizeof(defaulted(List<>())) == 1);
static_assert(sizeof(defaulted(List<char>(), 0, nullptr)) == 1);
static_assert(sizeof(defaulted(List<char>(), 0)) == 2);
static_assert(sizeof(defaulted(List<char>())) == 2);
static_assert(sizeof(defaulted<>(List<char>(), 0, Conv())) == 1);
static_assert(sizeof(defaulted<char>(List<char, long>(), 0, nullptr, nullptr)) == 1);
template <class... P> R<1> given(List<P...>, typename Box<P>::type *...);
template <class...> R<2> given(...);
static_assert(sizeof(given<char>(List<char, long>())) == 2);
static_assert(sizeof(given<char>(List<char, long>(), nullptr)) == 2);
static_assert(sizeof(given<char>(List<>(), nullptr)) == 2);
static_assert(sizeof(given<char, long>(List<char>(), nullptr)) == 2);
static_assert(sizeof(given<char, long>(List<char, long>(), nullptr, 0)) == 1);

// A pattern that deduces only through a pack expansion inside it: a failed
// match is a failed deduction.
template <class... P, class... Q>
R<1> nested(List<P...>, Pair<typename Box<P>::type, List<Q...>> *...);
R<2> nested(...);
static_assert(sizeof(nested(List<char>(), nullptr)) == 2);
static_assert(sizeof(nested(List<char>(), (Pair<int, List<long>> *)nullptr)) == 1);
static_assert(sizeof(nested(List<char, long>(), (Pair<int, List<long>> *)nullptr, nullptr)) == 2);

// A target type deduces the packs without a call: no argument is missing.
template <class... P, class... Q> int target(Pair<P, Q> *...);
int (*address)(Pair<int, char> *) = target;
template <> int target(Pair<int, long> *);
