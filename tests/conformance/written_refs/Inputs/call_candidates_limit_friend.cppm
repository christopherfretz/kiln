export module m;
extern "C++" { export extern "C" [[gnu::weak]] int probe(); }
extern "C++" { export template <class T> struct K { K(int); friend int probe() { return 1; } }; }
namespace q {
export struct E; export int shown(E *);
int touch(E *, const K<int> &);
struct E { friend int touch(E *, const K<int> &); friend int shown(E *); };
}
