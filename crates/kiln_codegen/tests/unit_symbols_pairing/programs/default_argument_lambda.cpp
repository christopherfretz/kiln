// The lambda-expression of a default argument, of a parameter type, of a
// default template argument or of a function type-id takes a number of the
// initializer it stands in.
int sink(int);
template <class T> struct Size { static constexpr int value = 1; };
inline int v = [](int q = [] { return sink(1); }()) { return q; }()
    + [] { static int s = sink(2); return ++s; }();
inline int w = [](decltype([] { return 1; })* p) { return p ? 1 : 2; }(nullptr)
    + [] { static int s = sink(3); return ++s; }();
inline int x = []<class T = decltype([] { return 1; })>() { return 1; }()
    + [] { static int s = sink(4); return ++s; }();
inline int y = int(sizeof(int (*)(decltype([] { return 1; }))))
    + [] { static int s = sink(5); return ++s; }();
inline int z = Size<int(decltype([] { return 1; }))>::value
    + [] { static int s = sink(6); return ++s; }();
// Nothing of these stands near the initializer of another scope.
namespace n {
inline int apart = [] { return sink(7); }()
    + [] { static int s = sink(8); return ++s; }();
}
int use() { return v + w + x + y + z + n::apart; }
