// Dependent conversion-function-ids in partial specialization arguments keep
// their written target types across substitution, so a failed lookup inside
// `operator <type-id>` records its failed key and caller delegation instead of
// failing open (WP-4704).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-conversion.refs

template<class...> using void_t = void;
template<class> struct Box {};
template<class T> struct Base { operator int(); };

struct X
#ifdef PROOF
    : Base<X>
#endif
{
#ifdef PROOF
  using conv = int;
  template<class> struct Box {};
  operator int();
  operator Box<int>();
  operator ::Box<int>();
#endif
};

struct TypedefOnly {
  using conv = int;
#ifdef PROOF
  operator int();
#endif
};

struct Fixed {
  operator int();
  operator void*();
};

// 1. Qualified-id conversion-function-id (the sole dependent lookup).
template<class T, class = void> struct PQual { static constexpr bool v = false; };
template<class T>
struct PQual<T, void_t<decltype(&T::operator typename T::conv)>> {
  static constexpr bool v = true;
};

// 2. Member dot conversion-function-id.
template<class T, class = void> struct PMemDot { static constexpr bool v = false; };
template<class T>
struct PMemDot<T, void_t<decltype((*(T*)0).operator typename T::conv())>> {
  static constexpr bool v = true;
};

// 3. Member arrow conversion-function-id.
template<class T, class = void> struct PMemArrow { static constexpr bool v = false; };
template<class T>
struct PMemArrow<T, void_t<decltype(((T*)0)->operator typename T::conv())>> {
  static constexpr bool v = true;
};

// 4. Member access with qualifier.
template<class T, class = void> struct PMemQual { static constexpr bool v = false; };
template<class T>
struct PMemQual<T, void_t<decltype((*(T*)0).Base<T>::operator typename T::conv())>> {
  static constexpr bool v = true;
};

// 5. Dependent template-id conversion target.
template<class T, class = void> struct PDepTmpl { static constexpr bool v = false; };
template<class T>
struct PDepTmpl<T, void_t<decltype(&T::operator typename T::template Box<int>)>> {
  static constexpr bool v = true;
};

// 6. Template-id with dependent arg conversion target.
template<class T, class = void> struct PTmplArg { static constexpr bool v = false; };
template<class T>
struct PTmplArg<T, void_t<decltype(&T::operator ::Box<typename T::conv>)>> {
  static constexpr bool v = true;
};

// 7. Non-dependent class with dependent and instantiation-dependent targets.
template<class T, class = void> struct PFixedQual { static constexpr bool v = false; };
template<class T>
struct PFixedQual<T, void_t<decltype(&Fixed::operator typename T::conv)>> {
  static constexpr bool v = true;
};

template<class T, class = void> struct PFixedVoid { static constexpr bool v = false; };
template<class T>
struct PFixedVoid<T, void_t<decltype((*(Fixed*)0).operator void_t<typename T::conv>*())>> {
  static constexpr bool v = true;
};

template<class T> concept CQual = PQual<T>::v;
template<class T> concept CQualAgain = PQual<T>::v;
template<class T> concept CMemDot = PMemDot<T>::v;
template<class T> concept CMemArrow = PMemArrow<T>::v;
template<class T> concept CMemQual = PMemQual<T>::v;
template<class T> concept CDepTmpl = PDepTmpl<T>::v;
template<class T> concept CTmplArg = PTmplArg<T>::v;
template<class T> concept CFixedQual = PFixedQual<T>::v;
template<class T> concept CFixedVoid = PFixedVoid<T>::v;

#if defined(PROOF) && !defined(EXPECT_PRIMARY)
static_assert(CQual<X> && CQualAgain<X> && CQual<TypedefOnly>);
static_assert(CMemDot<X> && CMemDot<TypedefOnly>);
static_assert(CMemArrow<X> && CMemArrow<TypedefOnly>);
static_assert(CMemQual<X> && CDepTmpl<X> && CTmplArg<X>);
static_assert(CFixedQual<X> && CFixedVoid<X>);
#else
static_assert(!CQual<X> && !CQualAgain<X> && !CQual<TypedefOnly>);
static_assert(!CMemDot<X> && !CMemDot<TypedefOnly>);
static_assert(!CMemArrow<X> && !CMemArrow<TypedefOnly>);
static_assert(!CMemQual<X> && !CDepTmpl<X> && !CTmplArg<X>);
static_assert(!CFixedQual<X> && !CFixedVoid<X>);
#endif
