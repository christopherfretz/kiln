// the call FAILS inside a substitution, so it has no row at all
extern "C" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } K(T *, T *); };
int touch(int *);
namespace acme { int touch(const K<int> &); int touch(int *, int); }
namespace NS { struct E { int v; }; }
template <class T> auto can(T t, int) -> decltype(touch(t), 1) { return 1; }
template <class T> int can(T, long) { return 0; }
#ifdef CONC
template <class T> concept C = requires(T t) { touch(t); };
int x = C<NS::E>;
#else
int x = can(NS::E{}, 0);
#endif
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
