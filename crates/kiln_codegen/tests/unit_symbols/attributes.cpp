// Attributes that leave a name alone.
int sink(int);
struct alignas(16) Al { int v; };
struct __attribute__((packed)) Pk { char c; int v; };
struct __attribute__((visibility("hidden"))) Vi { int g() { return 1; } };
struct [[nodiscard]] Nd { int v; };
struct [[deprecated]] Dp { int v; };
struct [[maybe_unused]] Mu { int v; };
struct __attribute__((unused)) Un { int v; };
struct __attribute__((may_alias)) Ma { int v; };
struct Nu { [[no_unique_address]] Mu m; int v; };
enum [[nodiscard]] En { en0 };
namespace __attribute__((visibility("default"))) vi { int f(int) { return 1; } }
namespace [[deprecated]] dp { int f(int) { return 1; } }
typedef int aliasing __attribute__((may_alias));
typedef int word __attribute__((mode(word)));
typedef int over_aligned __attribute__((aligned(16)));
int of_aligned(Al*, Al) { return 1; }
int of_packed(Pk*) { return 1; }
int of_nodiscard(Nd, En) { return 1; }
int of_deprecated(Dp*) { return 1; }
int of_maybe_unused(Mu) { return 1; }
int of_unused(Un) { return 1; }
int of_aliasing(Ma*, aliasing*) { return 1; }
int of_mode(word, word*) { return 1; }
int of_over_aligned(over_aligned*) { return 1; }
template <class T> int t(T) { return 1; }
template <int Nu::*> int member() { return 1; }
template <Mu Nu::*> int empty_member() { return 1; }
[[nodiscard]] int f_nodiscard(int) { return 1; }
[[deprecated]] int f_deprecated(int) { return 1; }
[[maybe_unused]] int f_maybe_unused(int) { return 1; }
[[noreturn]] void f_noreturn(int) { for (;;) {} }
__attribute__((unused)) int f_unused(int) { return 1; }
__attribute__((always_inline)) inline int f_always_inline(int) { return 1; }
__attribute__((noinline)) int f_noinline(int) { return 1; }
__attribute__((used)) int f_used(int) { return 1; }
__attribute__((weak)) int f_weak(int) { return 1; }
__attribute__((visibility("hidden"))) int f_visibility(int) { return 1; }
__attribute__((section(".text.own"))) int f_section(int) { return 1; }
__attribute__((format(printf, 1, 2))) int f_format(const char*, ...) { return 1; }
__attribute__((const)) int f_const(int) { return 1; }
__attribute__((pure)) int f_pure(int) { return 1; }
__attribute__((cold)) int f_cold(int) { return 1; }
__attribute__((hot)) int f_hot(int) { return 1; }
__attribute__((nothrow)) int f_nothrow(int) { return 1; }
__attribute__((aligned(32))) int f_aligned(int) { return 1; }
__attribute__((malloc)) void* f_malloc(int) { return nullptr; }
__attribute__((alloc_size(1))) void* f_alloc_size(int) { return nullptr; }
__attribute__((alloc_align(1))) void* f_alloc_align(int) { return nullptr; }
__attribute__((assume_aligned(8))) void* f_assume_aligned(int) { return nullptr; }
__attribute__((nonnull)) int f_nonnull(int*) { return 1; }
int f_nonnull_first(int*, int*) __attribute__((nonnull(1)));
int f_nonnull_first(int*, int*) { return 1; }
__attribute__((returns_nonnull)) int* f_returns_nonnull(int*) { static int x; return &x; }
__attribute__((returns_twice)) int f_returns_twice(int) { return 1; }
extern __attribute__((gnu_inline)) inline int f_gnu_inline(int) { return 1; }
__attribute__((artificial)) inline int f_artificial(int) { return 1; }
int f_parameter([[maybe_unused]] int a, int* b __attribute__((unused))) { return 1; }
int f_noreturn_type(void (*)(int) __attribute__((noreturn))) { return 1; }
struct S {
    __attribute__((noinline)) int m(int) { return 1; }
    [[nodiscard]] static int sm(int) { return 1; }
    __attribute__((aligned(16))) static int v;
    __attribute__((used)) S(int) { sink(1); }
};
int S::v = 1;
namespace n {
    __attribute__((weak)) int v_weak = 1;
    __attribute__((visibility("hidden"))) int v_visibility = 1;
    __attribute__((section(".data.own"))) int v_section = 1;
    alignas(16) int v_aligned = 1;
    [[maybe_unused]] int v_maybe_unused = 1;
    __attribute__((used)) int v_used = 1;
}
template <class T> __attribute__((noinline)) int t_noinline(T) { return 1; }
template <class T> struct __attribute__((visibility("default"))) Tv { int g() { return 1; } };
int labelled(int) asm("a_label");
int labelled(int) { return 1; }
int use() {
    t(Al()); t(Pk()); t(Vi()); t(Nd()); t(Dp()); t(Mu()); t(Un()); t(Ma()); t(en0); Vi().g();
    f_always_inline(1); f_artificial(1); S(1).m(1); S::sm(1); t_noinline(1); Tv<int>().g();
    t(&f_noreturn);
    return member<&Nu::v>() + empty_member<&Nu::m>();
}
// What clang adds by itself, and the program does not have.
namespace std {
    template <class A> struct vector { A* p; int size() const { return 1; } struct iterator { A* p; }; };
    template <class A> struct basic_string_view { const A* p; int size() const { return 1; } };
    template <class A> const A& max(const A& a, const A& b) { return a < b ? b : a; }
    template <class A> A&& move(A& a) { return static_cast<A&&>(a); }
}
extern "C" int abs(int) noexcept;
int of_std(std::vector<int>&, std::vector<int>::iterator, std::basic_string_view<char>) { return 1; }
struct [[gsl::Pointer]] Points { const char* p; Points(const char* s) : p(s) {} int size() const { return 1; } };
template <class A> struct [[gsl::Pointer(A)]] PointsTo { A* p; int size() const { return 1; } };
struct [[gsl::Owner]] Owns { int v; int size() { return 1; } static int count; };
int Owns::count = 1;
template <class A> struct [[gsl::Owner(A)]] OwnsOf { A* p; template <class B> int as(B) { return 1; } };
Points points(Owns&, PointsTo<char>, OwnsOf<Points>*) { return Points(""); }
int use_owners() { return Points("").size() + PointsTo<int>().size() + Owns().size() + OwnsOf<Owns>().as(1); }
int use_std(int x) {
    std::vector<int>().size(); std::basic_string_view<char>().size(); return abs(std::move(x)) + std::max(x, 1);
}
// idle _Z12f_gnu_inlinei _Z15f_always_inlinei _ZN1S{C1,C2,C5}EOS_ _ZN1S{C1,C2,C5}ERKS_
// idle _ZN2Al{C1,C2,C5}Ev _ZN2Dp{C1,C2,C5}Ev _ZN2Ma{C1,C2,C5}Ev _ZN2Mu{C1,C2,C5}Ev
// idle _ZN2Nd{C1,C2,C5}Ev _ZN2Pk{C1,C2,C5}Ev _ZN2TvIiE{C1,C2,C5}Ev _ZN2Un{C1,C2,C5}Ev
// idle _ZN2Vi{C1,C2,C5}Ev _ZN4Owns{C1,C2,C5}Ev _ZN6OwnsOfI4OwnsE{C1,C2,C5}Ev
// idle _ZN6Points{C1,C2,C5}EOS_ _ZN6Points{C1,C2,C5}ERKS_ _ZN8PointsToIiE{C1,C2,C5}Ev
// idle _ZNK8PointsToIcE4sizeEv _ZNSt17basic_string_viewIcE{C1,C2,C5}Ev
// idle _ZNSt6vectorIiE{C1,C2,C5}Ev abs
// left _Z15f_noreturn_typePFviE
// left _Z1tIPFviEEiT_
