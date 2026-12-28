// The rows of a key (spec/ast.md §18.16.9) when the qualifier of a destructor
// name, `N::B::~B()`, is looked up in the class of the object and the lookup
// fails there (WP-6274). The key names what `N` was, `None::N`, and the name that
// failed is `(unresolved)`: the namespace of the definition says nothing about
// it. The names are not dependent at the definition, so no account of the key
// would miss them.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-failed-lookup.refs
template <class T> T dv() noexcept;
struct Z { int size; };
namespace N {
struct B { int size; };
template <class> struct W {};
namespace M { struct B {}; }
}
struct None : Z { struct N {}; };
struct Other : Z {
  struct N {
    struct B {};
    template <class> struct W {};
    struct M { struct B {}; };
  };
};

// The last name fails, in each place that makes a key of its own.
template <class T> requires (noexcept(dv<T &>().N::B::~B())) int in_constraint(int);
template <class T> char in_constraint(...);
template <class T> concept Dtor = noexcept(dv<T &>().N::B::~B());
template <class T> auto in_return(int) -> decltype(dv<T *>()->N::B::~B(), 0);
template <class T> char in_return(...);
template <class T, class = decltype(dv<T *>()->N::B::~B())> int in_default(int);
template <class T> char in_default(...);

// A template-id fails.
template <class T> requires (noexcept(dv<T &>().N::template W<int>::~W<int>())) int id_constraint(int);
template <class T> char id_constraint(...);
template <class T> auto id_return(int) -> decltype(dv<T &>().N::template W<int>::~W<int>(), 0);
template <class T> char id_return(...);
template <class T, class = decltype(dv<T &>().N::template W<int>::~W<int>())> int id_default(int);
template <class T> char id_default(...);

// A name before the last one fails.
template <class T> requires (noexcept(dv<T &>().N::M::B::~B())) int middle_constraint(int);
template <class T> char middle_constraint(...);
template <class T> auto middle_return(int) -> decltype(dv<T &>().N::M::B::~B(), 0);
template <class T> char middle_return(...);
template <class T, class = decltype(dv<T &>().N::M::B::~B())> int middle_default(int);
template <class T> char middle_default(...);

static_assert(sizeof(in_constraint<None>(0)) == 1 && !Dtor<None>);
static_assert(sizeof(in_return<None>(0)) == 1 && sizeof(in_default<None>(0)) == 1);
static_assert(sizeof(id_constraint<None>(0)) == 1 && sizeof(id_return<None>(0)) == 1);
static_assert(sizeof(id_default<None>(0)) == 1);
static_assert(sizeof(middle_constraint<None>(0)) == 1 && sizeof(middle_return<None>(0)) == 1);
static_assert(sizeof(middle_default<None>(0)) == 1);

// Each name is found, and the object has another type: `B` has one row.
static_assert(sizeof(in_constraint<Other>(0)) == 1 && !Dtor<Other>);
static_assert(sizeof(in_return<Other>(0)) == 1 && sizeof(in_default<Other>(0)) == 1);
static_assert(sizeof(id_return<Other>(0)) == 1 && sizeof(middle_return<Other>(0)) == 1);

// `M` is no type at the definition: it is first looked up as one in `None::N`.
template <class T> requires (noexcept(dv<T &>().N::M::~B())) int type_constraint(int);
template <class T> char type_constraint(...);
static_assert(sizeof(type_constraint<None>(0)) == 1 && sizeof(type_constraint<Other>(0)) == 1);

// `Self` is no name at the definition. The template-id before the `~` fails in
// `NoTemplate::Self`; the second one is found, and a name in the arguments of
// the last one fails: that is not a name of the qualifier, so `N` of `T::N` has
// no row.
struct NoTemplate { struct Self {}; };
struct Argument {
  struct N {};
  struct Self { template <class> struct QQ { typedef QQ B; }; };
};
template <class T> concept OwnTemplate = noexcept(dv<T &>().Self::template QQ<int>::~QQ());
template <class T> concept OwnArgument = noexcept(dv<T &>().Self::template QQ<int>::~QQ<typename T::N::Y>());
static_assert(!OwnTemplate<NoTemplate> && !OwnArgument<Argument>);
