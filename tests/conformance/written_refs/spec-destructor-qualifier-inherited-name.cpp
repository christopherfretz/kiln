// The first name of the qualifier of a destructor name, `N::B::~B()`, when the
// class of the object only inherits it (WP-6274). The lookup searched the class
// `Own`, `One`, ... of the object, so the row of `N` names that class
// (`naming=`) and not only the base that has `N`: an `N` added to the class of
// the object would hide the one that was found. `naming=` is not printed when it
// is the class that `N` is a member of (`Own`).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-inherited-name.refs
template <class T> T dv() noexcept;
namespace N {
struct B {};
template <class> struct W {};
namespace M { struct B {}; }
}
struct E {
  struct N {};
  struct Self {};
};
struct F {
  struct N {};
  struct Self {};
};
struct Mid : E {};
struct Own { struct N {}; struct Self {}; };
struct One : E {};
struct Two : Mid {};
struct Using : E, F { using E::N; using E::Self; };
struct Typedef : E { typedef F::N N; typedef F::Self Self; };
struct Ambiguous : E, F {};

template <class T> auto last(int) -> decltype(dv<T &>().N::B::~B(), 0);
template <class T> char last(...);
template <class T> auto id(int) -> decltype(dv<T *>()->N::template W<int>::~W<int>(), 0);
template <class T> char id(...);
template <class T> auto middle(int) -> decltype(dv<T &>().N::M::B::~B(), 0);
template <class T> char middle(...);
template <class T> auto self(int) -> decltype(dv<T *>()->Self::B::~B(), 0);
template <class T> char self(...);
template <class T> auto self_id(int) -> decltype(dv<T &>().Self::template W<int>::~W(), 0);
template <class T> char self_id(...);
template <class T> auto self_middle(int) -> decltype(dv<T &>().Self::M::B::~B(), 0);
template <class T> char self_middle(...);
// The first name of a member's qualifier, and a type after `T::` to compare.
template <class T> auto member(int) -> decltype(dv<T &>().N::B::f(), 0);
template <class T> char member(...);
template <class T> auto self_member(int) -> decltype(dv<T &>().Self::B::f(), 0);
template <class T> char self_member(...);
template <class T> auto type(int) -> decltype(typename T::N::B(), 0);
template <class T> char type(...);
template <class T, class = void> struct Part { static const bool v = false; };
template <class T> struct Part<T, decltype(dv<T &>().N::M::~B())> { static const bool v = true; };
template <class T, class = void> struct SelfPart { static const bool v = false; };
template <class T> struct SelfPart<T, decltype(dv<T *>()->Self::B::~B())> { static const bool v = true; };
template <class T> concept Last = noexcept(dv<T &>().N::B::~B());
template <class T> concept Id = noexcept(dv<T &>().N::template W<int>::~W<int>());

template <class T> constexpr bool none =
    sizeof(last<T>(0)) == 1 && sizeof(id<T>(0)) == 1 && sizeof(middle<T>(0)) == 1 &&
    sizeof(self<T>(0)) == 1 && sizeof(self_id<T>(0)) == 1 && sizeof(self_middle<T>(0)) == 1 &&
    sizeof(member<T>(0)) == 1 && sizeof(self_member<T>(0)) == 1 && sizeof(type<T>(0)) == 1 &&
    !Part<T>::v && !SelfPart<T>::v && !Last<T> && !Id<T>;
static_assert(none<Own> && none<One> && none<Two> && none<Using> && none<Typedef> && none<Ambiguous>);

// The class has what the definition found, by a base's name for it.
struct Base { int size; };
struct Holder { typedef Base BB; };
struct Same : Base, Holder {};
using BB = Base;
template <class T> void same(T *t) { t->BB::~BB(); t->BB::size = 0; }
void use_same(Same *s) { same(s); }

// A second such access inside the first one: each `N` names the class of its own
// object (`Left`, then `Right`).
struct Nest { struct N { struct B { int f(); operator int(); }; }; };
struct Left : Nest, Nest::N::B {};
struct Right : Nest, Nest::N::B {};
template <class T, class U>
auto convert(int) -> decltype(dv<T &>().N::B::operator decltype(dv<U &>().N::B::f())());
template <class T, class U> char convert(...);
static_assert(sizeof(convert<Left, Right>(0)) == sizeof(int));
