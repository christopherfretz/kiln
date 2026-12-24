int un(); int disc(); int ddisc(); int inl(); int direct(); extern int ev; extern int uv; int typ(); int noex(); int never(); int req();
int a = sizeof(un()); decltype(typ()) t0; int b = sizeof(uv); static_assert(noexcept(noex()) || true);
template<class T> int f() { if constexpr (false) disc(); if constexpr (sizeof(T) == 1) ddisc(); return 0; }
inline int unused_inline() { return inl(); }
template<class T> int nn() { return never(); }
template<class T> concept Q = requires(T t) { req(); };
bool q = Q<int>;
int main() { return f<int>() + direct() + ev; }
