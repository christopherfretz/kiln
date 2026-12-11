// [temp.explicit]/3, [expr.prim.id.qual]/1,3 (WP-4917): explicit
// instantiations and elaborated-type-specifier references/friends allow a
// `decltype(...)` nested-name-specifier, while declarative tag forms
// (definitions, forward declarations, explicit/partial specializations),
// non-class `decltype(...)` qualifiers, and enumeration explicit
// instantiations are diagnosed identically to clang.
//@ verify
//@ std: c++20
//@ args: -ferror-limit=0

struct A {
  template <class T> struct B { int f() { return 42; } };
  struct Nested { int g() { return 7; } }; // expected-note {{non-templated declaration is here}}
  struct Fwd;
  template <class T> union U { T x; int h() { return 9; } };
  enum E { X = 1 };
};

template <class T> struct Outer {
  struct Inner {
    int k() { return 3; }
    template <class U> struct Deep { int d() { return 11; } };
  };
  struct Inner2 {};
  template <class U> struct Sub { int m() { return 5; } };
  enum E { Y = 2 };
  enum class EC { Z = 3 };
};

A a;
int ix;
Outer<int> o1;
Outer<long> o2;
Outer<short> get_o();

// Valid explicit instantiations and extern template declarations.
template struct decltype(a)::B<int>; // expected-note {{explicit instantiation definition is here}}
template class decltype(a)::B<short>;
template union decltype(a)::U<int>;
extern template struct decltype(a)::B<long>;
template struct decltype(a)::template B<unsigned>;
template struct decltype(o1)::Inner;
extern template struct decltype(o2)::Inner;
template struct decltype(o1)::Sub<double>;
extern template struct decltype(o2)::Sub<double>;
template struct decltype(o1)::Inner::Deep<int>;
template struct decltype(get_o())::Inner::template Deep<double>;
extern template struct decltype(a)::B<bool>;
template struct decltype(a)::B<bool>;

// Valid elaborated-type-specifiers outside explicit instantiation.
struct decltype(a)::B<int> elab_b;
struct decltype(a)::Nested elab_n;
enum decltype(a)::E elab_e = A::X;
void takes_elab(struct decltype(a)::B<int> *);
static_assert(sizeof(struct decltype(a)::B<int>) >= 1);

struct FriendHost {
  friend struct decltype(a)::B<int>;
  friend struct decltype(a)::Nested;
};

template <class T> struct DepOuter {
  template <class U> struct DepInner { int f() { return 1; } };
};
template <class T> struct DepFriendHost {
  static T t;
  friend struct decltype(t)::template DepInner<int>;
};
DepFriendHost<DepOuter<int>> dfh;

// Invalid: non-class decltype qualifiers (reference type and scalar type).
template struct decltype((a))::B<int>; // expected-error {{'decltype((a))' (aka 'A &') is not a class, namespace, or enumeration}} expected-error {{explicit instantiation of non-template struct 'B'}} expected-error {{forward declaration of struct cannot have a nested name specifier}}
template struct decltype((a))::Nested; // expected-error {{'decltype((a))' (aka 'A &') is not a class, namespace, or enumeration}}
template struct decltype((a))::template B<int>; // expected-error {{'decltype((a))' (aka 'A &') is not a class, namespace, or enumeration}}
template struct decltype(ix)::B<int>; // expected-error {{'decltype(ix)' (aka 'int') is not a class, namespace, or enumeration}} expected-error {{explicit instantiation of non-template struct 'B'}} expected-error {{forward declaration of struct cannot have a nested name specifier}}

// Invalid: enumerations cannot be explicitly instantiated.
template enum decltype(o1)::E; // expected-error {{enumerations cannot be explicitly instantiated}}
template enum class decltype(o1)::EC; // expected-error {{enumerations cannot be explicitly instantiated}}
extern template enum decltype(o1)::E; // expected-error {{enumerations cannot be explicitly instantiated}}

// Invalid: non-templated member class.
template struct decltype(a)::Nested; // expected-error {{explicit instantiation of non-templated type 'A::Nested'}}

// Invalid: declarative nested-name-specifier with decltype ([expr.prim.id.qual]/3).
template <> struct decltype(a)::B<float> { int f() { return 99; } }; // expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}
template <> struct decltype(a)::B<char>; // expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}
template <class T> struct decltype(a)::B<T *> {}; // expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}
template <> struct decltype(o1)::Inner2 {}; // expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}
struct decltype(a)::Nested; // expected-error {{forward declaration of struct cannot have a nested name specifier}} expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}
struct decltype(a)::Fwd {}; // expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}
template struct decltype(a)::B<signed char> {}; // expected-error {{explicit template instantiation cannot have a definition; if this definition is meant to be an explicit specialization, add '<>' after the 'template' keyword}} expected-error {{a 'decltype' specifier cannot be used in a declarative nested name specifier}}

// Invalid: extern template after explicit instantiation definition.
extern template struct decltype(a)::B<int>; // expected-error {{explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')}}
