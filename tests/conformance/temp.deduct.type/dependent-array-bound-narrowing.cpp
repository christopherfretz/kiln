// WP-4562: a deduced bound must fit the non-type parameter after its type
// is known. A narrowing candidate is dropped from overload resolution.
//@ expect: compile-ok
//@ std: c++20

template<class T, T N> char nt(int (&)[N], T);
long nt(...);

int a1[1];
int a2[2];
int a127[127];
int a128[128];
int a255[255];
int a256[256];
int a300[300];
enum class E { z };
enum Plain { p };
enum Fixed : unsigned { q };
int object;

static_assert(__is_same(decltype(nt(a1, false)), char));
static_assert(__is_same(decltype(nt(a2, false)), long));
static_assert(__is_same(decltype(nt(a127, static_cast<signed char>(0))), char));
static_assert(__is_same(decltype(nt(a128, static_cast<signed char>(0))), long));
static_assert(__is_same(decltype(nt(a255, static_cast<unsigned char>(0))), char));
static_assert(__is_same(decltype(nt(a256, static_cast<unsigned char>(0))), long));
static_assert(__is_same(decltype(nt(a300, static_cast<unsigned char>(0))), long));
static_assert(__is_same(decltype(nt(a300, static_cast<short>(0))), char));
static_assert(__is_same(decltype(nt(a1, E::z)), long));
static_assert(__is_same(decltype(nt(a1, p)), long));
static_assert(__is_same(decltype(nt(a1, q)), long));
static_assert(__is_same(decltype(nt(a1, 1.0f)), long));
static_assert(__is_same(decltype(nt(a1, &object)), long));
static_assert(__is_same(decltype(nt(a1, nullptr)), long));

template<class T, T N> char nx(int (&)[N]);
template<class T> long nx(...);
static_assert(__is_same(decltype(nx<E>(a1)), long));

template<class T, T N> char reversed(T, int (&)[N]);
long reversed(...);
static_assert(__is_same(decltype(reversed(static_cast<unsigned char>(0), a255)), char));
static_assert(__is_same(decltype(reversed(static_cast<unsigned char>(0), a300)), long));

template<class T, T N> T only(int (&)[N]);
static_assert(__is_same(decltype(only(a300)), decltype(sizeof(0))));

template<class T, T... N> char packed(T, int (&...values)[N]);
long packed(...);
static_assert(__is_same(decltype(packed(static_cast<unsigned char>(0))), char));
static_assert(__is_same(decltype(packed(static_cast<unsigned char>(0), a127, a255)), char));
static_assert(__is_same(decltype(packed(static_cast<unsigned char>(0), a127, a300)), long));
