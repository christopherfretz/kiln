// [class.friend]/1, [temp.friend], [class.abstract]/1: a class template can
// befriend a pure virtual member function of another class, and its
// specializations are not abstract (WP-5993: kiln rejected each
// instantiation).
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
struct M { virtual int m() = 0; virtual ~M() = 0; };
template <class T> struct P { friend int M::m(); friend M::~M(); T i; };
P<int> p{3};
static_assert(sizeof(P<int>) == sizeof(int) && !__is_abstract(P<int>));
template <class T> struct Q { friend int T::m(); T* i; };
Q<M> q{};
static_assert(sizeof(Q<M>) == sizeof(void*) && !__is_abstract(Q<M>));
// Its own pure virtual function still makes it abstract.
template <class T> struct R { friend int M::m(); virtual T r() = 0; };
static_assert(__is_abstract(R<int>));
