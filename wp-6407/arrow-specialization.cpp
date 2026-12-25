struct Tag {};
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); struct E {}; struct G { using nope = int; }; }
int hit(...);
template <class T> struct Inj { friend constexpr int flag(Tag) { return 1; } };
template <class T, class U> concept Is = true;
template <class T> concept Yes = true;
template <class T> using cref = const T &;
template <class T> struct Id { using t = T; };
template <class T> concept Z = requires { sizeof(T[0]); };
template <class T> struct Tr { using t = int; struct In {}; };
template <Z T> struct Tr<T> { using t = const char *; int nope; struct In { int nope; }; };
template<class T>struct Ar{int*operator->();};template<Z T>struct Ar<T>{struct N{int nope;};N*operator->();};
template <class X, class T> concept C = requires (X x, T t) { t->nope; hit(x); };
bool x = C<acme::E, Ar<acme::E>>;
