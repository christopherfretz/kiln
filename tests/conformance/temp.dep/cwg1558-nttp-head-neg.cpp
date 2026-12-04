// CWG 1558 ([temp.alias]): `Nope` twins for instantiation-dependent NTTP types
// in class, variable, alias, member function, concept, deduction guide, and
// function-template pack heads. Every use fails because
// `void_t<typename T::Nope> *` must be substituted even though its canonical
// type is `void *`.
//@ expect: compile-fail
//@ oracle: gcc
//@ args: -std=c++23
//@ diag: 27 error "no type named 'Nope' in 'n::S'"
//@ diag: 30 error "no type named 'Nope' in 'n::S'"
//@ diag: 33 error "no type named 'Nope' in 'n::S'"
//@ diag: 40 error "no matching member function for call to 'g'"
//@ diag: 41 error "no matching member function for call to 'gp'"
//@ diag: 43 error "no type named 'Nope' in 'n::S'"
//@ diag: 47 error "no matching function for call to 'fp'"
//@ diag: 49 error "no type named 'Nope' in 'n::S'"
//@ diag: 52 error "no type named 'Nope' in 'n::S'"
//@ diag: 55 error "no type named 'Nope' in 'n::S'"
//@ diag: 58 error "no type named 'Nope' in 'n::S'"
//@ diag: 63 error "no viable constructor or deduction guide for deduction of template arguments of 'GB'"

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
#define I void_t<typename T::Nope>

template <class T, I *P = nullptr> struct W {};
W<n::S> w;

template <class T, I *P = nullptr> int v = 0;
int u_v = v<n::S>;

template <class T, I *P = nullptr> using A = T;
A<n::S> a;

struct H {
  template <class T, I *P = nullptr> int g(T) { return 0; }
  template <class T, I *...Ps> int gp(T) { return 0; }
};
int u_g = H{}.g(n::S{});
int u_gp = H{}.gp(n::S{});

template <class T, I *P = nullptr> concept C = true;
static_assert(C<n::S>);

template <class T, I *...Ps> int fp(T) { return 1; }
int u_fp = fp(n::S{});

template <class T, I *...Ps> struct WP {};
WP<n::S, nullptr> wp;

template <class T, I *...Ps> int vp = 0;
int u_vp = vp<n::S, nullptr>;

template <class T, I *...Ps> using AP = T;
AP<n::S, nullptr> ap;

template <class T, I *...Ps> concept CP = true;
static_assert(CP<n::S, nullptr>);

template <class T> struct GB { GB(n::S) {} };
template <class T, I *P = nullptr> GB(T) -> GB<int>;
GB gb(n::S{});
