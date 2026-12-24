export module be_u:p;
export inline void f() { long h(int); }
export template <class T> constexpr int t(T) { long th(int); return 1; }
static_assert(t(1) == 1);
