// SFINAE heads and their repeated dependent names in class bodies.
//@ std: c++26
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-library-heads.refs
template <class...> using Void = void;

template <class T, class U, class = void> struct Rebind {};
template <class T, class U>
struct Rebind<T, U, Void<typename T::template rebind<U>::other>> {
  using type = typename T::template rebind<U>::other;
};
struct Allocator {
  template <class U> struct rebind { using other = U*; };
};
static_assert(__is_same(Rebind<Allocator, int>::type, int*));

template <class I, class = Void<>> struct IteratorTraits {};
template <class I>
struct IteratorTraits<I,
                      Void<typename I::iterator_category,
                           typename I::value_type,
                           typename I::difference_type,
                           typename I::pointer,
                           typename I::reference>> {
  typedef typename I::iterator_category iterator_category;
  typedef typename I::value_type value_type;
  typedef typename I::difference_type difference_type;
  typedef typename I::pointer pointer;
  typedef typename I::reference reference;
};
struct Iterator {
  using iterator_category = struct Category;
  using value_type = int;
  using difference_type = long;
  using pointer = int*;
  using reference = int&;
};
using Traits = IteratorTraits<Iterator>;
static_assert(__is_same(Traits::iterator_category, Iterator::iterator_category));
static_assert(__is_same(Traits::value_type, int));
static_assert(__is_same(Traits::difference_type, long));
static_assert(__is_same(Traits::pointer, int*));
static_assert(__is_same(Traits::reference, int&));

template <class Result, class Ret, bool = false, class = void> struct Invocable {};
template <class Result, class Ret>
struct Invocable<Result, Ret, false, Void<typename Result::type>> {
  using ResultType = typename Result::type;
};
struct CallResult { using type = int; };
static_assert(__is_same(Invocable<CallResult, long>::ResultType, int));

template <class CT, class Period1, class Period2, class = void> struct Duration {};
template <class CT, class Period1, class Period2>
struct Duration<CT, Period1, Period2, Void<typename CT::type>> {
  using CommonRep = typename CT::type;
};
struct CommonResult { using type = unsigned; };
struct P1 {};
struct P2 {};
static_assert(__is_same(Duration<CommonResult, P1, P2>::CommonRep, unsigned));

template <class...> struct Pack {};
template <class Head, class... Tail> struct Common { using type = Head; };
template <class CT, class Rest, class = void> struct Fold {};
template <class CT, class... Args>
struct Fold<CT, Pack<Args...>, Void<typename CT::type>>
    : Common<typename CT::type, Args...> {};
static_assert(__is_same(Fold<CommonResult, Pack<short, long>>::type, unsigned));
