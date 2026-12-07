// Audited special member-ids and declarator-ids in partial specializations:
// destructor names, qualified operator-ids, dependent template-template
// arguments, and member partials whose dependent type recurs in the body
// (WP-4704).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-special-ids.refs

template<class...> using void_t = void;
template<class> struct Wrap {};
template<template<class> class> struct UseTT {};
template<class T> struct Base { int operator+(); };

struct DtorTmplHolder {
  template<class> struct M {};
};

struct X
#ifdef PROOF
    : Base<X>, DtorTmplHolder::M<int>, DtorTmplHolder
#endif
{
#ifdef PROOF
  using D = X;
  using Y = int;
  using Q = X;
  using F = int;
  using SF = int;
  template<class> struct Box {};
  int operator+();
  static void* operator new(decltype(sizeof(0)));
  bool operator==(const X&) const;
  template<class> int operator-();
#endif
};

// 1. Destructor names in partial specialization arguments.
template<class T, class = void> struct PDtorDecltype { static constexpr bool v = false; };
template<class T>
struct PDtorDecltype<T, void_t<decltype(((T*)0)->~decltype(typename T::D{})())>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct PDtorWrap { static constexpr bool v = false; };
template<class T>
struct PDtorWrap<T, void_t<decltype(((Wrap<T>*)0)->~Wrap<typename T::D>())>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct PDtorLate { static constexpr bool v = false; };
template<class T>
struct PDtorLate<T, void_t<decltype((*(T*)0).~Q())>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct PDtorQual { static constexpr bool v = false; };
template<class T>
struct PDtorQual<T, void_t<decltype(((int*)0)->T::F::~SF())>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct PDtorLateTmpl { static constexpr bool v = false; };
template<class T>
struct PDtorLateTmpl<T, void_t<decltype((*(T*)0).~M<int>())>> {
  static constexpr bool v = true;
};

// 2. Qualified operator-function-ids in partial specialization arguments.
template<class T, class = void> struct POpPlus { static constexpr bool v = false; };
template<class T>
struct POpPlus<T, void_t<decltype(&T::operator+)>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct POpNew { static constexpr bool v = false; };
template<class T>
struct POpNew<T, void_t<decltype(&T::operator new)>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct POpEq { static constexpr bool v = false; };
template<class T>
struct POpEq<T, void_t<decltype((*(T*)0).T::operator==(*(T*)0))>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct POpBase { static constexpr bool v = false; };
template<class T>
struct POpBase<T, void_t<decltype((*(T*)0).Base<T>::operator+())>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct POpTmpl { static constexpr bool v = false; };
template<class T>
struct POpTmpl<T, void_t<decltype(&T::template operator-<int>)>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct PMemOpTmpl { static constexpr bool v = false; };
template<class T>
struct PMemOpTmpl<T, void_t<decltype((*(T*)0).template operator-<int>())>> {
  static constexpr bool v = true;
};

// 3. Dependent template-template argument.
template<class T, class = void> struct PTT { static constexpr bool v = false; };
template<class T>
struct PTT<T, void_t<UseTT<T::template Box>>> {
  static constexpr bool v = true;
};

// 4. Member partial whose dependent type appears in both head and body.
template<class Outer>
struct Holder {
  template<class U, class = void> struct Inner { static constexpr bool v = false; };
  template<class U>
  struct Inner<U, void_t<typename U::Y>> {
    using type = typename U::Y;
    static constexpr bool v = true;
  };
};

template<class T> concept CDtorDecltype = PDtorDecltype<T>::v;
template<class T> concept CDtorWrap = PDtorWrap<T>::v;
template<class T> concept CDtorLate = PDtorLate<T>::v;
template<class T> concept CDtorQual = PDtorQual<T>::v;
template<class T> concept CDtorLateTmpl = PDtorLateTmpl<T>::v;
template<class T> concept COpPlus = POpPlus<T>::v;
template<class T> concept COpNew = POpNew<T>::v;
template<class T> concept COpEq = POpEq<T>::v;
template<class T> concept COpBase = POpBase<T>::v;
template<class T> concept COpTmpl = POpTmpl<T>::v;
template<class T> concept CMemOpTmpl = PMemOpTmpl<T>::v;
template<class T> concept CTT = PTT<T>::v;
template<class T> concept CMemberPartial = Holder<int>::Inner<T>::v;

#if defined(PROOF) && !defined(EXPECT_PRIMARY)
static_assert(CDtorDecltype<X> && CDtorWrap<X> && CDtorLate<X> && CDtorQual<X> && CDtorLateTmpl<X>);
static_assert(COpPlus<X> && COpNew<X> && COpEq<X> && COpBase<X> && COpTmpl<X> && CMemOpTmpl<X>);
static_assert(CTT<X> && CMemberPartial<X>);
#else
static_assert(!CDtorDecltype<X> && !CDtorWrap<X> && !CDtorLate<X> && !CDtorQual<X> && !CDtorLateTmpl<X>);
static_assert(!COpPlus<X> && !COpNew<X> && !COpEq<X> && !COpBase<X> && !COpTmpl<X> && !CMemOpTmpl<X>);
static_assert(!CTT<X> && !CMemberPartial<X>);
#endif
