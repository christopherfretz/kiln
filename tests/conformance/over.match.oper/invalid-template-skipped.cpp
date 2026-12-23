// [over.match.oper]/3: a function template that is ill-formed is no
// candidate, and passing it over leaves the candidates before it as they were
// (WP-5610): the operands of `!=` below are not swapped, which gave a second
// error at each use, and the reversed form of a template that is the only
// candidate does not crash the compiler.
//@ verify
//@ std: c++20
struct I; // expected-note 4 {{forward declaration of 'I'}}
struct M { int v; };
bool operator!=(long, const M&);
template <class T> I operator==(const T&, char*) { throw 0; } // expected-error {{incomplete result type 'I' in function definition}}
bool k1 = 1 != M{};
struct N { int v; };
int operator!=(const N&, long);
template <class T> I operator==(char*, const T&) { throw 0; } // expected-error {{incomplete result type 'I' in function definition}}
int k2 = N{} != 1;
struct O {
  int v;
  int operator!=(long) const;
  template <class T> I operator==(T*) const { throw 0; } // expected-error {{incomplete result type 'I' in function definition}}
};
int k3 = O{} != 1;
struct P {
  template <class T> I operator==(T*) const { throw 0; } // expected-error {{incomplete result type 'I' in function definition}}
};
struct Q {};
template <class T, class U> concept equal = requires(const T& a, const U& b) { a == b; };
static_assert(!equal<Q, P>);
