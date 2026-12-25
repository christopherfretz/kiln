// The key rows of a destructor name `N::B::~B()` when the class of the object has
// a name of the qualifier that cannot be used there: a template without
// arguments, an incomplete class, a template that does not take the arguments.
// The row is `(unresolved)` and names what was found (`found=`), since a change
// of that declaration can make it usable (WP-6274). A private name is found: the
// access fails, no name does.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-unusable-name.refs
template <class T> T dv() noexcept;
namespace N {
struct B {};
template <class> struct W { struct B {}; };
namespace M { struct B {}; }
}
struct Template { template <class> struct N {}; };
struct Incomplete { struct N { struct M; }; };
struct NoType { struct N { template <int> struct W {}; }; };
class PrivateN { struct N { struct B {}; }; };
struct PrivateB { class N { struct B {}; }; };

template <class T> auto first(int) -> decltype(dv<T &>().N::B::~B(), 0);
template <class T> char first(...);
template <class T> auto middle(int) -> decltype(dv<T &>().N::M::B::~B(), 0);
template <class T> char middle(...);
template <class T> auto id(int) -> decltype(dv<T &>().N::template W<int>::~W<int>(), 0);
template <class T> char id(...);
template <class T> auto in_id(int) -> decltype(dv<T &>().N::template W<int>::B::~B(), 0);
template <class T> char in_id(...);
static_assert(sizeof(first<Template>(0)) == 1 && sizeof(middle<Incomplete>(0)) == 1);
static_assert(sizeof(id<NoType>(0)) == 1 && sizeof(in_id<NoType>(0)) == 1);
static_assert(sizeof(first<PrivateN>(0)) == 1 && sizeof(first<PrivateB>(0)) == 1);

// `~B` names the object's own class and is private: no name gets the blame, so
// the failure has no place (`at=`).
struct PrivateSelf { class N { typedef PrivateSelf B; }; };
template <class T> auto self(int) -> decltype(dv<T *>()->N::B::~B(), 0);
template <class T> char self(...);
static_assert(sizeof(self<PrivateSelf>(0)) == 1);
