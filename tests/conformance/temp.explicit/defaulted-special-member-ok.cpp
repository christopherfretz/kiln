// [temp.explicit], [dcl.fct.def.default]/5, [except.spec]/4: explicit
// instantiation of in-class `= default` special members (all six), defaulted
// comparisons (`operator==`, `operator<=>`, both in-class and out-of-line),
// members of nested class templates, `extern template` followed by `template`,
// and omitting `noexcept` on explicit instantiation (WP-3972).
//@ expect: compile-ok
//@ std: c++20
#include <compare>

template <class T>
struct B {
  int x = 0;
  B() = default;
  B(const B &) = default;
  B(B &&) = default;
  B &operator=(const B &) = default;
  B &operator=(B &&) = default;
  ~B() = default;
  bool operator==(const B &) const = default;
  std::strong_ordering operator<=>(const B &) const = default;
};

// Member explicit instantiations without enclosing class explicit instantiation.
template B<int>::B();
template B<int>::B(const B<int> &);
template B<int>::B(B<int> &&);
template B<int> &B<int>::operator=(const B<int> &);
template B<int> &B<int>::operator=(B<int> &&);
template B<int>::~B();
template bool B<int>::operator==(const B<int> &) const;
template std::strong_ordering B<int>::operator<=>(const B<int> &) const;

// Out-of-line defaulted comparisons and special members.
template <class T>
struct Out {
  int x = 0;
  Out();
  ~Out();
  bool operator==(const Out &) const;
  std::strong_ordering operator<=>(const Out &) const;
};
template <class T> Out<T>::Out() = default;
template <class T> Out<T>::~Out() = default;
template <class T> bool Out<T>::operator==(const Out &) const = default;
template <class T> std::strong_ordering Out<T>::operator<=>(const Out &) const = default;

template Out<int>::Out();
template Out<int>::~Out();
template bool Out<int>::operator==(const Out<int> &) const;
template std::strong_ordering Out<int>::operator<=>(const Out<int> &) const;

// Members of nested class and nested class template.
template <class T>
struct Outer {
  struct Inner {
    Inner() = default;
    Inner(const Inner &) = default;
    Inner(Inner &&) = default;
    Inner &operator=(const Inner &) = default;
    Inner &operator=(Inner &&) = default;
    ~Inner() = default;
    bool operator==(const Inner &) const = default;
  };
  template <class U>
  struct InnerT {
    InnerT() = default;
    InnerT(const InnerT &) = default;
    InnerT &operator=(const InnerT &) = default;
    ~InnerT() = default;
  };
};
template Outer<int>::Inner::Inner();
template Outer<int>::Inner::Inner(const Outer<int>::Inner &);
template Outer<int>::Inner::Inner(Outer<int>::Inner &&);
template Outer<int>::Inner &Outer<int>::Inner::operator=(const Outer<int>::Inner &);
template Outer<int>::Inner &Outer<int>::Inner::operator=(Outer<int>::Inner &&);
template Outer<int>::Inner::~Inner();
template bool Outer<int>::Inner::operator==(const Outer<int>::Inner &) const;
template Outer<int>::InnerT<long>::InnerT();
template Outer<int>::InnerT<long>::InnerT(const Outer<int>::InnerT<long> &);
template Outer<int>::InnerT<long> &
Outer<int>::InnerT<long>::operator=(const Outer<int>::InnerT<long> &);
template Outer<int>::InnerT<long>::~InnerT();

// `extern template` followed by `template` (member and class).
template <class T>
struct Ext {
  Ext() = default;
  ~Ext() = default;
};
extern template Ext<int>::Ext();
template Ext<int>::Ext();
extern template struct Ext<long>;
template Ext<long>::Ext();
template Ext<long>::~Ext();

// Omitting `noexcept` on explicit instantiation ([except.spec]/4).
template <class T>
struct Noex {
  Noex() noexcept = default;
  Noex(Noex &&) noexcept = default;
  Noex &operator=(Noex &&) noexcept = default;
  ~Noex() noexcept = default;
};
template Noex<int>::Noex();
template Noex<int>::Noex(Noex<int> &&);
template Noex<int> &Noex<int>::operator=(Noex<int> &&);
template Noex<int>::~Noex();

// In-class `= default` that is implicitly deleted for a specialization.
struct NoDefault {
  NoDefault() = delete;
};
template <class T>
struct Wrap {
  T t;
  Wrap() = default;
};
template Wrap<NoDefault>::Wrap();
