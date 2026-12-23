namespace std { class type_info { public: virtual ~type_info(); }; }
template<class T> struct V { virtual void f() { T::nope; } };
#if B == 1
const std::type_info &a(V<int> &r) { return typeid(r); }
#elif B == 2
unsigned a(V<int> &r) { return sizeof(typeid(r)); }
#else
void a(V<int> &r) { r.f(); }
#endif
