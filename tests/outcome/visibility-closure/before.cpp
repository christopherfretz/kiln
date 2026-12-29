namespace std { class type_info { public: virtual ~type_info(); const char *n; }; }
namespace __attribute__((type_visibility("hidden"))) N {
inline const void * f() { auto l = [] { return 1; }; return &typeid(l); }
}
const void *g() { return N::f(); }
