// Failed Alias, DefaultArg, and PartialMatch keys across the four
// requirement-only poison sites, including found-but-unusable and ambiguous
// late unqualified destructor-name lookups (WP-4704).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-default-special-ids.refs

template<class...> using void_t = void;
template<class T> struct Base {
  operator int();
};

struct Missing : Base<Missing> {
#ifdef PROOF
  using Q = Missing;
  using R = int;
  operator int();
#endif
};

struct WrongType {
#ifdef PROOF
  using Q = WrongType;
#else
  using Q = int;
#endif
};

struct NonType {
#ifdef PROOF
  using Q = NonType;
#else
  int Q;
#endif
};

struct SameBase1 {
  using Q = int;
};
struct SameBase2 {
  using Q = int;
};
struct SameBases : SameBase1, SameBase2 {
#ifdef PROOF
  using Q = SameBases;
#endif
};

struct AmbBase1 {
  using Q = char;
};
struct AmbBase2 {
  using Q = int;
};
struct AmbBases : AmbBase1, AmbBase2 {
#ifdef PROOF
  using Q = AmbBases;
#endif
};

struct WrongTmpl {
#ifdef PROOF
  template<class> using M = WrongTmpl;
#else
  template<class> struct M {};
#endif
};

// Site 1: CXXPseudoDestructorExpr (Alias, DefaultArg, PartialMatch).
template<class T> using ADtor = decltype((*(T*)0).~Q());
template<class T, class U = decltype((*(T*)0).~Q())> struct WDtor {};
template<class T, class = void> struct PDtor {
  static constexpr bool v = false;
};
template<class T> struct PDtor<T, void_t<decltype((*(T*)0).~Q())>> {
  static constexpr bool v = true;
};
template<class T> using ADtorTmpl = decltype((*(T*)0).~M<int>());

// Site 2: CXXDependentScopeMemberExpr (qualified member conversion-function-id).
template<class T> using AMemConv = decltype((*(T*)0).Base<T>::operator typename T::R());
template<class T, class U = decltype((*(T*)0).Base<T>::operator typename T::R())>
struct WMemConv {};

// Site 3: DependentScopeDeclRefExpr (qualified conversion-function-id).
template<class T> using AQualConv = decltype(&T::operator typename T::R);
template<class T, class U = decltype(&T::operator typename T::R)> struct WQualConv {};

// Site 4: implicit_dependent_member (qualified conversion-function-id in derived class).
template<class T> struct ImplHolder : T {
  using T::operator int;
  template<class U> using AImpl = decltype(&ImplHolder::operator typename U::R);
};

template<class T> concept CADtor = requires { typename ADtor<T>; };
template<class T> concept CWDtor = requires { typename WDtor<T>; };
template<class T> concept CPDtor = PDtor<T>::v;
template<class T> concept CADtorTmpl = requires { typename ADtorTmpl<T>; };
template<class T> concept CAMemConv = requires { typename AMemConv<T>; };
template<class T> concept CWMemConv = requires { typename WMemConv<T>; };
template<class T> concept CAQualConv = requires { typename AQualConv<T>; };
template<class T> concept CWQualConv = requires { typename WQualConv<T>; };
template<class T> concept CAImplConv = requires { typename ImplHolder<T>::template AImpl<T>; };

#ifdef PROOF
static_assert(CADtor<Missing> && CWDtor<Missing> && CPDtor<Missing>);
static_assert(CADtor<WrongType> && CWDtor<WrongType> && CPDtor<WrongType>);
static_assert(CADtor<NonType>);
static_assert(CADtor<SameBases> && CWDtor<SameBases> && CPDtor<SameBases>);
static_assert(CADtor<AmbBases> && CWDtor<AmbBases> && CPDtor<AmbBases>);
static_assert(CADtorTmpl<WrongTmpl>);
static_assert(CAMemConv<Missing> && CWMemConv<Missing>);
static_assert(CAQualConv<Missing> && CWQualConv<Missing>);
static_assert(CAImplConv<Missing>);
#else
static_assert(!CADtor<Missing> && !CWDtor<Missing> && !CPDtor<Missing>);
static_assert(!CADtor<WrongType> && !CWDtor<WrongType> && !CPDtor<WrongType>);
static_assert(!CADtor<NonType>);
static_assert(!CADtor<SameBases> && !CWDtor<SameBases> && !CPDtor<SameBases>);
static_assert(!CADtor<AmbBases> && !CWDtor<AmbBases> && !CPDtor<AmbBases>);
static_assert(!CADtorTmpl<WrongTmpl>);
static_assert(!CAMemConv<Missing> && !CWMemConv<Missing>);
static_assert(!CAQualConv<Missing> && !CWQualConv<Missing>);
static_assert(!CAImplConv<Missing>);
#endif
