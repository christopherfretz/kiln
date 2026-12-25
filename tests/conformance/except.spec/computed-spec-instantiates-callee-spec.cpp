// Computing the exception specification of an implicitly declared, defaulted
// or inheriting member instantiates the specification of each member it calls
// ([except.spec]/7-8), also where the caller does not write `noexcept`.
// `Tr<T, K>::value` instantiates `Q<T, K>::a`, which completes the array's
// type; `Tr<Y, K>::value` does not (WP-5829).
//@ std: c++20

struct X { int v; };
struct Y { int v; };
template <class T, int K> struct Q { static int a[]; };
template <class T, int K> int Q<T, K>::a[sizeof(T)] = {};
template <class T, int K> struct Tr { static constexpr bool value = sizeof(Q<T, K>::a) > 0; };
template <int K> struct Tr<Y, K> { static constexpr bool value = true; };
template <class T> T &dv() noexcept;

// default-implicit
template <class T> struct B0 { B0(long, long); B0() noexcept(Tr<T, 0>::value) {} };
template <class T> struct M0 { B0<T> t; };
template <class T, class = decltype(M0<T>())> struct S0 { using type = decltype(Q<T, 0>::a); };
static_assert(__is_same(S0<X>::type, int[4]));
static_assert(__is_same(S0<Y>::type, int[]));

// default-defaulted
template <class T> struct B1 { B1(long, long); B1() noexcept(Tr<T, 1>::value) {} };
template <class T> struct M1 { B1<T> t; M1() = default; };
template <class T, class = decltype(M1<T>())> struct S1 { using type = decltype(Q<T, 1>::a); };
static_assert(__is_same(S1<X>::type, int[4]));
static_assert(__is_same(S1<Y>::type, int[]));

// copy-implicit
template <class T> struct B2 { B2(long, long); B2(const B2 &) noexcept(Tr<T, 2>::value) {} };
template <class T> struct M2 { B2<T> t; };
template <class T, class = decltype(M2<T>(dv<const M2<T>>()))> struct S2 { using type = decltype(Q<T, 2>::a); };
static_assert(__is_same(S2<X>::type, int[4]));
static_assert(__is_same(S2<Y>::type, int[]));

// copy-defaulted
template <class T> struct B3 { B3(long, long); B3(const B3 &) noexcept(Tr<T, 3>::value) {} };
template <class T> struct M3 { B3<T> t; M3(const M3 &) = default; };
template <class T, class = decltype(M3<T>(dv<const M3<T>>()))> struct S3 { using type = decltype(Q<T, 3>::a); };
static_assert(__is_same(S3<X>::type, int[4]));
static_assert(__is_same(S3<Y>::type, int[]));

// move-implicit
template <class T> struct B4 { B4(long, long); B4(B4 &&) noexcept(Tr<T, 4>::value) {} };
template <class T> struct M4 { B4<T> t; };
template <class T, class = decltype(M4<T>(static_cast<M4<T> &&>(dv<M4<T>>())))> struct S4 { using type = decltype(Q<T, 4>::a); };
static_assert(__is_same(S4<X>::type, int[4]));
static_assert(__is_same(S4<Y>::type, int[]));

// move-defaulted
template <class T> struct B5 { B5(long, long); B5(B5 &&) noexcept(Tr<T, 5>::value) {} };
template <class T> struct M5 { B5<T> t; M5(M5 &&) = default; };
template <class T, class = decltype(M5<T>(static_cast<M5<T> &&>(dv<M5<T>>())))> struct S5 { using type = decltype(Q<T, 5>::a); };
static_assert(__is_same(S5<X>::type, int[4]));
static_assert(__is_same(S5<Y>::type, int[]));

// destructor-implicit
template <class T> struct B6 { B6(long, long); ~B6() noexcept(Tr<T, 6>::value) {} };
template <class T> struct M6 { B6<T> t; };
template <class T, class = decltype(dv<M6<T>>().~M6())> struct S6 { using type = decltype(Q<T, 6>::a); };
static_assert(__is_same(S6<X>::type, int[4]));
static_assert(__is_same(S6<Y>::type, int[]));

// destructor-defaulted
template <class T> struct B7 { B7(long, long); ~B7() noexcept(Tr<T, 7>::value) {} };
template <class T> struct M7 { B7<T> t; ~M7() = default; };
template <class T, class = decltype(dv<M7<T>>().~M7())> struct S7 { using type = decltype(Q<T, 7>::a); };
static_assert(__is_same(S7<X>::type, int[4]));
static_assert(__is_same(S7<Y>::type, int[]));

// copy-assignment-implicit
template <class T> struct B8 { B8(long, long); B8 &operator=(const B8 &) noexcept(Tr<T, 8>::value) { return *this; } };
template <class T> struct M8 { B8<T> t; };
template <class T, class = decltype(dv<M8<T>>() = dv<const M8<T>>())> struct S8 { using type = decltype(Q<T, 8>::a); };
static_assert(__is_same(S8<X>::type, int[4]));
static_assert(__is_same(S8<Y>::type, int[]));

// copy-assignment-defaulted
template <class T> struct B9 { B9(long, long); B9 &operator=(const B9 &) noexcept(Tr<T, 9>::value) { return *this; } };
template <class T> struct M9 { B9<T> t; M9 &operator=(const M9 &) = default; };
template <class T, class = decltype(dv<M9<T>>() = dv<const M9<T>>())> struct S9 { using type = decltype(Q<T, 9>::a); };
static_assert(__is_same(S9<X>::type, int[4]));
static_assert(__is_same(S9<Y>::type, int[]));

// move-assignment-implicit
template <class T> struct B10 { B10(long, long); B10 &operator=(B10 &&) noexcept(Tr<T, 10>::value) { return *this; } };
template <class T> struct M10 { B10<T> t; };
template <class T, class = decltype(dv<M10<T>>() = static_cast<M10<T> &&>(dv<M10<T>>()))> struct S10 { using type = decltype(Q<T, 10>::a); };
static_assert(__is_same(S10<X>::type, int[4]));
static_assert(__is_same(S10<Y>::type, int[]));

// move-assignment-defaulted
template <class T> struct B11 { B11(long, long); B11 &operator=(B11 &&) noexcept(Tr<T, 11>::value) { return *this; } };
template <class T> struct M11 { B11<T> t; M11 &operator=(M11 &&) = default; };
template <class T, class = decltype(dv<M11<T>>() = static_cast<M11<T> &&>(dv<M11<T>>()))> struct S11 { using type = decltype(Q<T, 11>::a); };
static_assert(__is_same(S11<X>::type, int[4]));
static_assert(__is_same(S11<Y>::type, int[]));

// inherited
template <class T> struct B12 { B12(long, long); B12(int) noexcept(Tr<T, 12>::value) {} };
template <class T> struct M12 : B12<T> { using B12<T>::B12; };
template <class T, class = decltype(M12<T>(1))> struct S12 { using type = decltype(Q<T, 12>::a); };
static_assert(__is_same(S12<X>::type, int[4]));
static_assert(__is_same(S12<Y>::type, int[]));

// equality-member
template <class T> struct B13 { B13(long, long); bool operator==(const B13 &) const noexcept(Tr<T, 13>::value) { return true; } };
template <class T> struct M13 { B13<T> t; bool operator==(const M13 &) const = default; };
template <class T, class = decltype(dv<M13<T>>() == dv<M13<T>>())> struct S13 { using type = decltype(Q<T, 13>::a); };
static_assert(__is_same(S13<X>::type, int[4]));
static_assert(__is_same(S13<Y>::type, int[]));

// equality-friend
template <class T> struct B14 { B14(long, long); bool operator==(const B14 &) const noexcept(Tr<T, 14>::value) { return true; } };
template <class T> struct M14 { B14<T> t; friend bool operator==(const M14 &, const M14 &) = default; };
template <class T, class = decltype(dv<M14<T>>() == dv<M14<T>>())> struct S14 { using type = decltype(Q<T, 14>::a); };
static_assert(__is_same(S14<X>::type, int[4]));
static_assert(__is_same(S14<Y>::type, int[]));
