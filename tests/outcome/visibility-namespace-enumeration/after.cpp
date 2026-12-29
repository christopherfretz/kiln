namespace std { class type_info { public: virtual ~type_info(); const char *n; }; }
namespace N {
enum class E {};
}
const void *g() { return &typeid(N::E); }
