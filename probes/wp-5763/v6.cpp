// the call sits in the signature of a candidate that is itself not selected
extern "C" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme { int touch(const K<int> &); }
namespace NS { struct E { int v; }; }
template <class T, int = sizeof(touch(T{}))> int outer(T, long);   // viable, loses
template <class T, int = sizeof(touch(T{}))> typename T::none outer(T, int);   // deduction fails
int outer(NS::E, int);
int x = outer(NS::E{}, 'c') * 0;
int outer(NS::E, int) { return 0; }
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
