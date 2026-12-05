// WP-4591, [temp.deduct.type]/14 and /20.
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc

using Size = decltype(sizeof(0));
using Byte = unsigned char;
int small[3];
int large[300];
Byte bytes[3];

template<class T, T N> auto later(int (&)[N], T) -> decltype(N) { return N; }
template<class T, T N> auto earlier(T, int (&)[N]) -> decltype(N);
template<class T, T N> auto only(int (&)[N]) -> decltype(N);
template<class T, T N> auto element(T (&)[N]) -> decltype(N);
template<class T, T N> auto body(int (&)[N], T) { return N; }

static_assert(__is_same(decltype(later(small, Byte{})), Byte));
static_assert(__is_same(decltype(earlier(Byte{}, small)), Byte));
static_assert(__is_same(decltype(later(large, 0)), int));
static_assert(__is_same(decltype(only(small)), Size));
static_assert(__is_same(decltype(only<Byte>(small)), Byte));
static_assert(__is_same(decltype(only<Byte, 3>(small)), Byte));
static_assert(__is_same(decltype(element(bytes)), Byte));
static_assert(__is_same(decltype(body(small, Byte{})), Byte));

using Function = Byte (*)(int (&)[3], Byte);
static_assert(static_cast<Function>(&later) == &later<Byte, 3>);
template Byte later(int (&)[3], Byte);

template<Byte> struct Code {};
template<class T, T N> auto bound_first(int (&)[N], Code<N>) -> decltype(N);
template<class T, T N> auto template_id_first(Code<N>, int (&)[N]) -> decltype(N);
static_assert(__is_same(decltype(bound_first(small, Code<3>{})), Byte));
static_assert(__is_same(decltype(template_id_first(Code<3>{}, small)), Byte));

template<class... T> struct Types {};
template<class T, T... N> auto packed(T, int (&...values)[N]) -> Types<decltype(N)...>;
static_assert(__is_same(decltype(packed(Byte{}, small, small)), Types<Byte, Byte>));
