template<class T> struct S { static constexpr int v = sizeof(T); };
inline int w = 2;
const int& id(const int& i) { return i; }
namespace n {
int a() { return id(S<int>::v) + w; }
int stay() { return 1; }
int b() { return id(S<long>::v) + id(S<int>::v); }
}
