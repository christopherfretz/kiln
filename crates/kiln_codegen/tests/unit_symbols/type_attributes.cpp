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
// idle _Z4sinki _ZN1S{C1,C2,C5}Ev
// left _Z14plain_functionPFviE
// left _Z1tIPFviEEvT_
// left _Z1tIPU8sysv_abiFvvEEvT_
// left _Z3owni
// left _Z3usePU8sysv_abiFvvEPFviE
// left _Z5namedPU8sysv_abiFvvE
// left _Z6nestedPFvPU8sysv_abiFvvEE
// left _Z7take_msPU6ms_abiFviE
// left _Z9take_sysvPU8sysv_abiFvvE
// left _ZN1BIPU8sysv_abiFvvEE1mES1_
// left _ZN1BIPU8sysv_abiFvvEE1sE
// left _ZN1S1aEPU8sysv_abiFvvE
// left _ZN1S1dEv
