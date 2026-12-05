// WP-4579, [dcl.constexpr]/1 and [dcl.inline]/6.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 20:18 error "inline declaration of 'x' follows non-inline definition"
//@ diag: 19:14 note "previous definition is here"
//@ diag: 24:33 error "inline declaration of 'x' follows non-inline definition"
//@ diag: 23:29 note "previous definition is here"
//@ diag: 28:28 error "inline declaration of 'x' follows non-inline definition"
//@ diag: 27:24 note "previous definition is here"
//@ diag: 32:33 error "inline declaration of 'x' follows non-inline definition"
//@ diag: 31:16 note "previous definition is here"
//@ diag: 32:33 error "thread-local declaration of 'x' follows non-thread-local declaration"
//@ diag: 31:16 note "previous definition is here"
//@ diag: 36:46 error "inline declaration of 'x' follows non-inline definition"
//@ diag: 35:42 note "previous definition is here"

struct S { static const int x; };
const int S::x = 1;
constexpr int S::x;

struct InitializedAgain { static const int x; };
const int InitializedAgain::x = 1;
constexpr int InitializedAgain::x = 2;

struct InClassInit { static const int x = 5; };
const int InClassInit::x;
constexpr int InClassInit::x;

struct Tls { static const int x; };
const int Tls::x = 6;
thread_local constexpr int Tls::x;

template<class T> struct Template { static const int x; };
template<class T> const int Template<T>::x = 8;
template<class T> constexpr int Template<T>::x;
