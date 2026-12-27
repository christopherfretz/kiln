// Each attribute that leaves a name alone, on what may have it.
#define A(...) __attribute__((__VA_ARGS__))
int sink(int);
A(aligned(32)) int f_aligned(int) { return 1; }
A(alloc_align(1)) void* f_alloc_align(int) { return nullptr; }
A(alloc_size(1)) void* f_alloc_size(int) { return nullptr; }
A(always_inline) inline int f_always_inline(int) { return 1; }
A(annotate("x")) int f_annotate(int) { return 1; }
A(artificial) inline int f_artificial(int) { return 1; }
A(assume_aligned(8)) void* f_assume_aligned(int) { return nullptr; }
A(cold) int f_cold(int) { return 1; }
A(const) int f_const(int) { return 1; }
A(constructor) void f_constructor() {}
[[deprecated]] int f_deprecated(int) { return 1; }
A(destructor) void f_destructor() {}
int f_diagnose_if(int x) A(diagnose_if(false, "x", "warning"));
int f_diagnose_if(int) { return 1; }
A(error("x")) int f_error(int);
int f_error(int) { return 1; }
A(warning("x")) int f_warning(int);
int f_warning(int) { return 1; }
A(exclude_from_explicit_instantiation) int f_excluded(int) { return 1; }
A(flatten) int f_flatten(int) { return 1; }
A(format(printf, 1, 2)) int f_format(const char*, ...) { return 1; }
extern A(gnu_inline) inline int f_gnu_inline(int) { return 1; }
A(hot) int f_hot(int) { return 1; }
A(leaf) int f_leaf(int);
int f_leaf(int) { return 1; }
int f_lifetimebound(int& x A(lifetimebound)) { return 1; }
A(malloc) void* f_malloc(int) { return nullptr; }
[[maybe_unused]] int f_maybe_unused(int) { return 1; }
A(nodebug) int f_nodebug(int) { return 1; }
[[nodiscard]] int f_nodiscard(int) { return 1; }
int f_noescape(int* p A(noescape)) { return 1; }
A(noinline) int f_noinline(int) { return 1; }
A(nonnull) int f_nonnull(int*) { return 1; }
[[noreturn]] void f_noreturn(int) { for (;;) {} }
A(nothrow) int f_nothrow(int) { return 1; }
A(no_instrument_function) int f_no_instrument(int) { return 1; }
A(no_sanitize("address")) int f_no_sanitize(int) { return 1; }
A(no_stack_protector) int f_no_stack_protector(int) { return 1; }
A(optnone, noinline) int f_optnone(int) { return 1; }
A(pure) int f_pure(int) { return 1; }
A(retain, used) int f_retain(int) { return 1; }
A(returns_nonnull) int* f_returns_nonnull(int*) { static int x; return &x; }
A(returns_twice) int f_returns_twice(int) { return 1; }
A(section(".text.own")) int f_section(int) { return 1; }
A(unavailable("x")) int f_unavailable(int) { return 1; }
A(unused) int f_unused(int) { return 1; }
A(used) int f_used(int) { return 1; }
A(visibility("hidden")) int f_visibility(int) { return 1; }
A(weak) int f_weak(int) { return 1; }
int f_mode(int x A(mode(DI))) { return 1; }
int f_labelled(int) asm("a_label");
int f_labelled(int) { return 1; }
namespace n {
    struct Made { int v; Made(int) { sink(1); } };
    A(aligned(16)) int v_aligned = 1;
    A(init_priority(200)) Made v_priority(1);
    A(nocommon) int v_nocommon = 1;
    A(require_constant_initialization) int v_constant = 1;
    A(section(".data.own")) int v_section = 1;
    A(tls_model("initial-exec")) thread_local int v_tls = 1;
    A(unused) int v_unused = 1;
    A(used) int v_used = 1;
    A(visibility("hidden")) int v_visibility = 1;
    A(weak) int v_weak = 1;
    A(mode(DI)) int v_mode = 1;
}
struct A(aligned(16)) C_aligned { int g() { return 1; } };
struct A(packed) C_packed { char c; int v; int g() { return 1; } };
struct A(may_alias) C_may_alias { int g() { return 1; } };
struct A(trivial_abi) C_trivial { int v; int g() { return 1; } };
struct A(type_visibility("default")) C_type_visibility { int g() { return 1; } };
struct A(visibility("default")) C_visibility { int g() { return 1; } };
struct A(unused) C_unused { int g() { return 1; } };
struct [[deprecated]] C_deprecated { int g() { return 1; } };
struct [[nodiscard]] C_nodiscard { int g() { return 1; } };
struct [[gsl::Owner]] C_owner { int g() { return 1; } };
struct [[gsl::Pointer]] C_pointer { int g() { return 1; } };
template <class T> struct Preferred;
using Preferred_int = Preferred<int>;
template <class T> struct A(preferred_name(Preferred_int)) Preferred { int g() { return 1; } };
enum [[nodiscard]] E_nodiscard { e0 };
int of_enum(E_nodiscard) { return 1; }
template <class T> A(noinline) int t_noinline(T) { return 1; }
// Kiln knows it, and has an attribute for it.
extern "C" int abs(int) noexcept;
namespace std { template <class T> const T& max(const T& a, const T& b) { return a < b ? b : a; } }
int use() {
    f_always_inline(1); f_artificial(1); t_noinline(1); t_noinline(C_aligned()); n::v_tls++;
    return C_aligned().g() + C_packed().g() + C_may_alias().g() + C_trivial().g()
        + C_type_visibility().g() + C_visibility().g() + C_unused().g() + C_deprecated().g()
        + C_nodiscard().g() + C_owner().g() + C_pointer().g() + Preferred_int().g()
        + abs(std::max(1, 2));
}
