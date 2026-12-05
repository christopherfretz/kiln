// WP-4607: concrete deductions and bounds with no other deduction of T
// still allow the fixed overload to win.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

template<class T, T N> using Bytes = char __attribute__((vector_size(N)));
template<class T, T N> using Lanes = char __attribute__((ext_vector_type(N)));
using Byte4 = Bytes<unsigned, 4>;
using Lane4 = Lanes<unsigned, 4>;

template<class T, T N> char vector_only(Bytes<T, N>);
template<class = void> long vector_only(Byte4);
static_assert(__is_same(decltype(vector_only(Byte4{})), long));

template<class T, T N> char concrete_vector(T, Lanes<T, N>);
template<class = void> long concrete_vector(unsigned char, Lane4);
static_assert(__is_same(decltype(concrete_vector((unsigned char)0, Lane4{})), long));

template<class T, T N> char bitint_only(_BitInt(N));
template<class = void> long bitint_only(_BitInt(4));
static_assert(__is_same(decltype(bitint_only((_BitInt(4))0)), long));

// Ordinary deduction checks whether a second argument's type can hold the bound.
using Narrow = unsigned _BitInt(3);
template<class T, T N> char vector_fits(Lanes<T, N>, T);
long vector_fits(...);
static_assert(__is_same(decltype(vector_fits(Lane4{}, Narrow{})), char));
static_assert(__is_same(decltype(vector_fits(Lanes<unsigned, 8>{}, Narrow{})), long));

template<class T, T N> char bitint_fits(T, _BitInt(N));
long bitint_fits(...);
static_assert(__is_same(decltype(bitint_fits(Narrow{}, (_BitInt(4))0)), char));
static_assert(__is_same(decltype(bitint_fits(Narrow{}, (_BitInt(8))0)), long));
