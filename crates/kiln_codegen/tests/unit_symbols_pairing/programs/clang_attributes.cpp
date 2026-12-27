// Attributes only clang knows, some of which it has other names for.
int sink(int);
void il(int) __attribute__((internal_linkage));
void il(int) {}
__attribute__((internal_linkage)) int ilv = 1;
__attribute__((internal_linkage)) inline int ili = sink(1);
struct __attribute__((internal_linkage)) Il { int g() { return 1; } static int s; };
int Il::s = 1;
struct Ilm { __attribute__((internal_linkage)) int g() { return 1; } Ilm() { sink(1); } };
extern "C" __attribute__((overloadable)) void ov(int) {}
__attribute__((overloadable)) void ovc(int) {}
void as1(__attribute__((address_space(1))) int*) {}
template <class T> void t(T) {}
int objects(void* const __attribute__((pass_object_size(0)))) { return 1; }
struct __attribute__((trivial_abi)) Tv { int v; };
int trivial(Tv) { return 1; }
namespace __attribute__((annotate("x"))) an { int f(int) { return 1; } }
void use() {
    il(1); ilv++; ili++; Il().g(); Il::s++; Ilm().g(); ov(1); ovc(1); as1(nullptr);
    t((__attribute__((address_space(1))) int*)nullptr); trivial(Tv()); an::f(1);
}
