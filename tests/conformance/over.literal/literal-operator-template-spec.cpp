// [over.literal], [dcl.meaning], [temp.expl.spec], [temp.explicit],
// [temp.friend], [temp.names]/5: explicit specializations, explicit
// instantiations, friend declarations, and negative diagnostic cases for
// literal operator templates.
//@ verify
//@ args: -std=c++20 -Wno-deprecated-literal-operator -ferror-limit=0

namespace N {
template <char...>
int operator""_x(); // expected-note {{explicit instantiation refers here}}
template <char...>
int operator"" _y();
} // namespace N

template <>
int N::operator""_x<'1'>() {
  return 1;
}
template <>
int N::template operator""_x<'2'>() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 2;
}
template <>
int N::operator"" _y<'1'>() {
  return 11;
}
template <>
int N::template operator"" _y<'2'>() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 12;
}

template <char...>
int operator""_g(); // expected-note {{explicit instantiation refers here}}
template <>
int operator""_g<'3'>() {
  return 3;
}
template <>
int (operator""_g<'6'>)() {
  return 6;
}
template <>
auto operator""_g<'7'>() -> int {
  return 7;
}
template <>
int ::operator""_g<'4'>() { // expected-warning {{extra qualification on member 'operator""_g'}}
  return 4;
}
template <>
int ::template operator""_g<'5'>() { // expected-warning {{extra qualification on member 'operator""_g'}}
  return 5;
}

inline namespace Inl {
template <char...>
int operator""_inl();
}
template <>
int operator""_inl<'1'>() {
  return 6;
}

// C++20 class-type NTTP string literal operator templates.
struct Str {
  char data[4];
  constexpr Str(const char (&s)[3]) : data{s[0], s[1], s[2], 0} {}
};
template <Str S>
int operator""_s();
template <>
int operator""_s<Str{"ab"}>() {
  return 42;
}

namespace M {
template <Str S>
int operator""_ms();
} // namespace M
template <>
int M::operator""_ms<Str{"cd"}>() {
  return 43;
}
template <>
int M::template operator""_ms<Str{"ef"}>() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 44;
}

// Overloaded literal operator templates in the same namespace.
namespace Ov {
template <char...>
int operator""_ov();
template <Str S>
int operator""_ov();
} // namespace Ov
template <>
int Ov::operator""_ov<'1'>() {
  return 10;
}
template <>
int Ov::template operator""_ov<'2'>() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 20;
}
template <>
int Ov::operator""_ov<Str{"ab"}>() {
  return 30;
}
template <>
int Ov::template operator""_ov<Str{"cd"}>() { // expected-warning {{'template' cannot be used after a declarative nested name specifier}}
  return 40;
}

// Explicit instantiations (definitions and extern declarations): no warnings.
namespace E {
template <char...>
int operator""_e() {
  return 7;
}
} // namespace E
template int E::operator""_e<'1'>();
extern template int E::operator""_e<'2'>();
template int E::template operator""_e<'3'>();
extern template int E::template operator""_e<'4'>();

template <char...>
int operator""_ge() {
  return 8;
}
template int operator""_ge<'1'>();
template int ::operator""_ge<'2'>();
template int ::template operator""_ge<'3'>();

// Friend declarations naming literal operator template specializations.
namespace F {
template <char...>
int operator""_f();
struct S {
  friend int F::operator""_f<'1'>();
  friend int F::template operator""_f<'2'>();
};
} // namespace F

// Negative cases and DR482 extra-qualification ordering.
namespace N {
template <>
int N::template operator""_x<'9'>() { // expected-warning {{extra qualification on member 'operator""_x'}}
  return 9;
}
template <>
int N::operator""_x<'8'>() { // expected-warning {{extra qualification on member 'operator""_x'}}
  return 8;
}
int N::operator""_x<'7'>() { // expected-warning {{extra qualification on member 'operator""_x'}}
                             // expected-error@-1 {{template specialization requires 'template<>'}}
  return 7;
}
} // namespace N

int operator""_nt(unsigned long long);
template <>
int operator""_nt<'1'>() { // expected-error {{no function template matches function template specialization 'operator""_nt'}}
  return 1;
}
template <>
int operator""_undef<'1'>() { // expected-error {{no function template matches function template specialization 'operator""_undef'}}
  return 1;
}
int operator""_nt2<'1'>() { // expected-error {{template specialization requires 'template<>'}}
                            // expected-error@-1 {{no function template matches function template specialization 'operator""_nt2'}}
  return 1;
}

namespace M2 {
template <char...>
int operator""_m();
} // namespace M2
int M2::operator""_m<'1'>() { // expected-error {{template specialization requires 'template<>'}}
  return 1;
}

template <class T>
int operator""_p<'1'>() { // expected-error {{function template partial specialization is not allowed}}
  return 1;
}

// [over.literal]/1, [dcl.meaning]: non-function declarators cannot use a
// literal-operator-id (qualified or unqualified, with or without template
// arguments or initializers).
template <>
int operator""_g<'4'>; // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
template <>
int operator""_g<'4'> = 1; // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
int operator""_g<'4'>; // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
int operator""_g; // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
template <>
int (*operator""_g<'4'>)(); // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
template <>
int operator""_g<'4'>[2]; // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
typedef int operator""_g<'4'>; // expected-error {{typedef name must be an identifier}}
template <char C>
int operator""_g<C>; // expected-error {{'operator""_g' cannot be the name of a variable or data member}}
template <>
int N::operator""_x<'4'>; // expected-error {{'operator""_x' cannot be the name of a variable or data member}}
template <>
int N::operator""_x<'4'> = 1; // expected-error {{'operator""_x' cannot be the name of a variable or data member}}
template int operator""_g<'4'>; // expected-error {{explicit instantiation of 'operator""_g' does not refer to a function template, variable template, member function, member class, or static data member}}
template int N::operator""_x<'4'>; // expected-error {{explicit instantiation of 'operator""_x' does not refer to a function template, variable template, member function, member class, or static data member}}

// [over.literal]/2: non-namespace scope qualifiers cannot have a literal
// operator member (function or non-function).
struct C {};
template <>
int C::operator""_x<'4'>() { // expected-error-re {{non-namespace scope 'C{{(::)?}}' cannot have a literal operator member}}
  return 4;
}
template <>
int C::operator""_x<'4'>; // expected-error-re {{non-namespace scope 'C{{(::)?}}' cannot have a literal operator member}}
enum En {};
template <>
int En::operator""_x<'4'>() { // expected-error-re {{non-namespace scope 'En{{(::)?}}' cannot have a literal operator member}}
  return 4;
}

// [temp.friend], [temp.expl.spec]: friend literal-operator function template
// partial specializations are ill-formed in both classes and class templates,
// whether unqualified or namespace-qualified.
namespace FZ {
template <char...>
int operator""_z();
} // namespace FZ
template <char...>
int operator""_z();

struct FriendPartialSpec {
  template <char... U>
  friend int operator""_z<'1'>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int operator""_z<U...>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int FZ::operator""_z<'1'>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int FZ::operator""_z<U...>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int operator""_z<'1'>; // expected-error {{friends can only be classes or functions}}
  friend int operator""_z<'1'>; // expected-error {{friends can only be classes or functions}}
  template <char... U>
  friend int FZ::operator""_z<'1'>; // expected-error {{friends can only be classes or functions}}
  template <char... U>
  friend int operator""_z();
  template <char... U>
  friend int FZ::operator""_z();
};

template <class T>
struct FriendPartialSpecTemplate {
  template <char... U>
  friend int operator""_z<'1'>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int operator""_z<U...>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int FZ::operator""_z<'1'>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  friend int FZ::operator""_z<U...>(); // expected-error {{function template partial specialization is not allowed}}
};
template struct FriendPartialSpecTemplate<int>;

// [temp.expl.spec], [over.literal]: non-friend member literal-operator
// partial specialization and non-function member declarator.
struct MemberPartialSpec {
  template <char... U>
  int operator""_z<'1'>(); // expected-error {{function template partial specialization is not allowed}}
  template <char... U>
  int operator""_z<'1'>; // expected-error {{'operator""_z' cannot be the name of a variable or data member}}
};
