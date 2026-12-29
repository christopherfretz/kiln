namespace std { class type_info { public: virtual ~type_info(); const char *n; }; }
namespace __attribute__((type_visibility("hidden"))) N {
inline const void * f() { enum E { A }; return &typeid(E); }
}
const void *g() { return N::f(); }
