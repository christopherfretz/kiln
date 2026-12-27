// Attributes of types, which g++ may write.
int sink(int);
typedef void (__attribute__((sysv_abi)) *Sysv)();
typedef void Plain(int);
void take_sysv(void (__attribute__((sysv_abi)) *)()) {}
void take_ms(void (__attribute__((ms_abi)) *)(int)) {}
template <class T> void t(T) {}
template <class T> struct B { void m(T) {} static T s; };
template <class T> T B<T>::s;
struct S { void a(Sysv) {} auto d() { return Sysv(); } };
void named(Sysv) {}
void nested(void (*)(Sysv)) {}
void plain_function(Plain*) {}
int no_function(int*, const S&) { return 1; }
extern "C" void c_name(Sysv) {}
void __attribute__((sysv_abi)) own(int) {}
void use(Sysv s, Plain* p) {
    t(s); t(p); B<Sysv> b; b.m(s); B<Sysv>::s = s; S().a(s); S().d(); t(1); own(1);
}
