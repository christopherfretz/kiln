// WP-6004: [temp.inst]/7: a variable template specialization whose type comes
// from its initializer is not defined where it is only named: no storage, no
// guard, no start-up entry. `<2>` is the control: used.
int e(int);
struct D { int id; D(int); ~D(); };
template <class T, class U> constexpr bool same = false;
template <class T> constexpr bool same<T, T> = true;
template <class T> concept Int = same<T, int>;

template <int I> auto plain = e(I);
template <int I> inline auto inl = e(I);
template <int I> static auto internal = e(I);
template <int I> const auto constant = e(I);
template <int I> inline decltype(auto) dauto = e(I);
template <int I> inline auto *ptr = new int(e(I));
template <int I> inline auto object = D(I);
template <int I> [[gnu::used]] inline auto kept = e(I);
template <int I> thread_local inline auto tls = e(I);
template <int I> inline Int auto constrained = e(I);
template <int I> [[gnu::used]] auto kept_constant = 3;
namespace n { template <int I> inline auto inner = e(I); }
struct M { template <int I> static inline auto in = e(I); };
template <class T> struct C { static inline auto member = e(1); };

#define MOST(I) F(plain<I>) F(inl<I>) F(internal<I>) F(dauto<I>) F(ptr<I>) F(object<I>) F(kept<I>) \
  F(tls<I>) F(constrained<I>) F(kept_constant<I>)
#define ALL(I) MOST(I) F(constant<I>) F(n::inner<I>) F(M::in<I>)
#define F(v) + sizeof(decltype(v) *)
unsigned long type = 0 ALL(1) + sizeof(decltype(C<int>::member));
#undef F
#define F(v) + sizeof(v)
unsigned long size = 0 ALL(3);
#undef F
template <class T> bool names = requires { inl<4>; object<4>; kept<4>; };
bool named = names<int>;
#define F(v) (void)&v;
template <class T> void never() { ALL(5) }
template <class T> void discards() {
  if constexpr (sizeof(T) == 1) { ALL(6) }
}
template void discards<int>();
void unused(const void * = &object<7>, int = plain<7>);

// A constant and a reference are defined without an odr-use.
template <int I> [[gnu::used]] inline const auto value = I;
template <int I> inline auto &ref = *new int(e(I));
int reads = value<1>;
// Its value is needed, its type alone is not.
int bound[sizeof(int[value<2>])];
template <int I> [[gnu::used]] inline const auto dynamic = e(I);
int no_value[sizeof(dynamic<1>)];
template <class T> void names_ref() { (void)&ref<1>; }

// Defined here whatever names it: an explicit specialization.
template <int I> inline auto explicitly = e(I);
template <> inline auto explicitly<1> = e(8);
using Explicit = decltype(explicitly<1>);
// A written type: instantiated by a use, in a function that is not emitted.
template <int I> [[gnu::used]] inline constexpr int written = I;
template <int I> auto reads_written() { return written<I>; }
using Reads = decltype(reads_written<1>());
// Named in an unevaluated operand of a constant expression.
int no_type[sizeof(decltype(dynamic<2>))];
// The parameter's bound needs the value.
template <int I> [[gnu::used]] inline const auto bound_value = I;
using Lambda = decltype([](int (&)[bound_value<1>]) {});
// A member template of a class template instance. clang 19 does not know the
// type before an odr-use, but that it is a reference.
template <class T> struct N { template <int I> static inline auto &ref = *new int(e(I)); };
template <class T> void names_member() { (void)&N<int>::ref<1>; }
void used() { MOST(2) }
// Used in a function that is not emitted.
inline void not_called() { (void)&inl<8>; }
auto generic = [](auto) { return &kept<8>; };
// A constant of a `used` template where only its type or its size is wanted.
template <int I> [[gnu::used]] inline const auto unwanted = I;
using Unwanted = decltype(unwanted<1>);
int unwanted_size = sizeof(unwanted<2>);
template <int I> [[gnu::used]] constexpr auto unwanted_constexpr = I;
using UnwantedConstexpr = decltype(unwanted_constexpr<1>);
struct Members { template <int I> [[gnu::used]] static constexpr auto unwanted = I; };
using UnwantedMember = decltype(Members::unwanted<1>);
template <class T> struct Of { template <int I> [[gnu::used]] static constexpr auto unwanted = I; };
template <class T> using Unwanted2 = decltype(Of<T>::template unwanted<1>);
Unwanted2<int> *unwanted_pointer;
template <class T> void unwanted_noexcept() noexcept(noexcept(Of<T>::template unwanted<2>)) {}
template void unwanted_noexcept<int>();
// The control: used.
const int *wanted_member = &Of<int>::unwanted<3>;
