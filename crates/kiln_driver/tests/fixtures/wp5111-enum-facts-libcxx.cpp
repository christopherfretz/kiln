#include <type_traits>
#include <concepts>

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(SZ)); };
template <bool, class A, class> struct Pick { using type = A; };
template <class A, class B> struct Pick<false, A, B> { using type = B; };
enum E9 : Pick<noexcept(W<long>()), char, int>::type {};
enum CE9 : int {};

template <class U> using StdUnsigned = IC<decltype(sizeof(int)), sizeof(std::make_unsigned_t<U>)>;
template <class U> using Q1 = IC<bool, std::is_convertible_v<U, int>>;
template <class U> using Q2 = IC<bool, std::convertible_to<U, int>>;
template <class U> using Q3 = IC<bool, std::is_enum_v<U> && std::is_convertible_v<U, int>>;

using transformed = StdUnsigned<E9>;
using clean = StdUnsigned<CE9>;
using convertible = Q1<E9>;
using concept_convertible = Q2<E9>;
using enum_convertible = Q3<E9>;
static_assert(transformed::value == (std::is_same_v<SZ, long> ? sizeof(char) : sizeof(int)));
static_assert(clean::value == sizeof(int));
static_assert(convertible::value && concept_convertible::value && enum_convertible::value);

// The standard trait reaches the same enum field layout query as the builtin.
template <class U> struct EnumStorage { U a; int b; };
template <class U> using R5s = IC<bool, std::has_unique_object_representations_v<EnumStorage<U>>>;
using enum_r5s = R5s<E9>;
using enum_c5s = R5s<CE9>;
static_assert(enum_r5s::value == std::is_same_v<SZ, int> && enum_c5s::value);
