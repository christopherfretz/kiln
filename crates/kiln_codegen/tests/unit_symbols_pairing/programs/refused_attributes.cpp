// Attributes that one of the families writes into a name, or that make other
// functions of one name.
#define A(...) __attribute__((__VA_ARGS__))
int sink(int);
int f_enable_if(int x) A(enable_if(true, "x"));
int f_enable_if(int) { return 1; }
int f_object_size(void* const p A(pass_object_size(0))) { return 1; }
A(internal_linkage) int f_internal(int) { return 1; }
A(internal_linkage) int v_internal = 1;
namespace n { A(internal_linkage) inline int v_internal = sink(1); }
struct A(internal_linkage) Internal { int g() { return 1; } static int s; };
int Internal::s = 1;
A(target_clones("avx", "default")) int f_clones(int) { return 1; }
A(target("avx")) int f_target(int) { return 1; }
A(ms_abi) int f_ms(int) { return 1; }
int f_original(int) { return 1; }
int f_alias(int) A(alias("_Z10f_originali"));
extern "C" A(overloadable) void ov(int) {}
extern "C" { A(overloadable) void ovd(double) {} }
A(overloadable) void ovc(int) {}
template <class T> void t(T) {}
void f_space(A(address_space(1)) int*) {}
void f_deep_space(A(address_space(1)) int**) {}
struct S { void m(A(address_space(1)) int*) {} };
int use() {
    t((A(address_space(1)) int*)nullptr); S().m(nullptr); ov(1);
    return f_enable_if(1) + f_internal(1) + v_internal + n::v_internal + Internal().g() + Internal::s
        + f_clones(1) + f_target(1) + f_ms(1) + f_alias(1);
}
