namespace __attribute__((visibility("protected"))) N {
int f() { return 1; }
inline int i() { return 2; }
int v = 1;
struct S { virtual ~S(); };
S::~S() {}
enum class E { A };
int declared();
extern int undefined;
struct D { virtual void key(); };
extern "C" int al() __attribute__((alias("target")));
extern "C" int va __attribute__((alias("object")));
extern "C" int fi() __attribute__((ifunc("resolver")));
}
extern "C" int target() { return 1; }
extern "C" int object = 1;
extern "C" void *resolver() { return (void *)target; }
namespace std { class type_info { public: virtual ~type_info(); const char *n; }; }
const void *enumeration() { return &typeid(N::E); }
int use() { N::D d; d.key(); return N::i() + N::declared() + N::undefined; }
